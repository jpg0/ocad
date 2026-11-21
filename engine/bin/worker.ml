let () =
  let libdir = Sys.argv.(1) in
  Host.init ~libdir;

  Sys.set_signal Sys.sigalrm
    (Sys.Signal_handle (fun _ -> Host.timed_out := true; raise Host.Timeout));
  let arm ms =
    ignore
      (Unix.setitimer Unix.ITIMER_REAL
         { Unix.it_interval = 0.; it_value = float_of_int ms /. 1000. })
  in
  let disarm () =
    ignore (Unix.setitimer Unix.ITIMER_REAL { Unix.it_interval = 0.; it_value = 0. })
  in

  let input = Protocol.reader Unix.stdin in
  let supervisor = Unix.getppid () in
  let rec next_header () =
    match Protocol.read_line input ~timeout:1.0 with
    | `Line line -> Some line
    | `Closed -> None
    | `Idle -> if Unix.getppid () = supervisor then next_header () else None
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
