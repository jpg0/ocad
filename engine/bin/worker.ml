let () =
  set_binary_mode_in stdin true;
  set_binary_mode_out stdout true;
  let libdir = Sys.argv.(1) in
  Host.init ~libdir;

  let watchdog_seq = ref 0 in
  let watchdog_mu = Mutex.create () in
  let arm, disarm =
    if Sys.win32 then
      let arm_win32 ms =
        Mutex.lock watchdog_mu;
        incr watchdog_seq;
        let seq = !watchdog_seq in
        Mutex.unlock watchdog_mu;
        let deadline = Unix.gettimeofday () +. (float_of_int ms /. 1000.) in
        ignore
          (Thread.create
             (fun () ->
               let rec wait () =
                 let rem = deadline -. Unix.gettimeofday () in
                 if rem <= 0. then (
                   Mutex.lock watchdog_mu;
                   let still_active = !watchdog_seq = seq in
                   Mutex.unlock watchdog_mu;
                   if still_active then Host.timed_out := true)
                 else (
                   Thread.delay (min 0.05 rem);
                   Mutex.lock watchdog_mu;
                   let still_active = !watchdog_seq = seq in
                   Mutex.unlock watchdog_mu;
                   if still_active then wait ())
               in
               wait ())
             ())
      in
      let disarm_win32 () =
        Mutex.lock watchdog_mu;
        incr watchdog_seq;
        Mutex.unlock watchdog_mu
      in
      (arm_win32, disarm_win32)
    else (
      Sys.set_signal Sys.sigalrm
        (Sys.Signal_handle (fun _ -> Host.timed_out := true; raise Host.Timeout));
      let arm_unix ms =
        ignore
          (Unix.setitimer Unix.ITIMER_REAL
             { Unix.it_interval = 0.; it_value = float_of_int ms /. 1000. })
      in
      let disarm_unix () =
        ignore (Unix.setitimer Unix.ITIMER_REAL { Unix.it_interval = 0.; it_value = 0. })
      in
      (arm_unix, disarm_unix))
  in

  let input = Protocol.reader Unix.stdin in
  let next_header =
    if Sys.win32 then
      fun () ->
        match Protocol.read_line input ~timeout:(-1.0) with
        | `Line line -> Some line
        | `Closed | `Idle -> None
    else
      let supervisor = Unix.getppid () in
      let rec poll () =
        match Protocol.read_line input ~timeout:1.0 with
        | `Line line -> Some line
        | `Closed -> None
        | `Idle -> if Unix.getppid () = supervisor then poll () else None
      in
      poll
  in

  let rec loop () =
    match next_header () with
    | None -> ()
    | Some line -> (
        match Protocol.split line with
        | [ "PING" ] ->
            Protocol.frame stdout "PONG" "";
            loop ()
        | [ "QUIT" ] -> ()
        | "EVAL" :: _id :: deadline :: rest -> (
            let deg, len =
              match rest with
              | deg :: len :: _ -> (float_of_string deg, int_of_string len)
              | len :: _ -> (15., int_of_string len)
              | [] -> (15., 0)
            in
            match Protocol.read_bytes input len with
            | None -> ()
            | Some src -> (
                arm (int_of_string deadline);
                let result =
                  try Host.eval_model ~deg src
                  with exn ->
                    Error (Host.diagnostic ~phase:"crash" ~message:(Printexc.to_string exn))
                in
                disarm ();
                (match result with
                | Ok json -> Protocol.reply stdout "OK" "0" json
                | Error diag -> Protocol.reply stdout "ERR" "0" diag);
                loop ()))
        | _ ->
            Protocol.reply stdout "BAD" "0" "";
            loop ())
  in
  loop ()
