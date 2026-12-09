type worker_handle = {
  pid : int;
  r_fd : Unix.file_descr;
  reader : Protocol.reader;
  oc : out_channel;
  mutable evals : int;
}

type worker_state =
  | Ready of worker_handle
  | Retired of worker_handle
  | Dead

let spawn ~bin ~libdir ~cpu =
  let i_r, i_w = Unix.pipe ~cloexec:true () in
  let o_r, o_w = Unix.pipe ~cloexec:true () in
  let pid =
    if Sys.win32 then
      Unix.create_process bin [| bin; libdir |] i_r o_w Unix.stderr
    else
      let cmd =
        Printf.sprintf "ulimit -t %d -f %d; exec %s %s" cpu 200000
          (Filename.quote bin) (Filename.quote libdir)
      in
      Unix.create_process "/bin/sh" [| "/bin/sh"; "-c"; cmd |] i_r o_w Unix.stderr
  in
  Unix.close i_r;
  Unix.close o_w;
  let oc = Unix.out_channel_of_descr i_w in
  set_binary_mode_out oc true;
  Ready { pid; r_fd = o_r; reader = Protocol.reader o_r; oc; evals = 0 }

let dispose_handle h =
  (try
     if Sys.win32 then
       ignore (Sys.command (Printf.sprintf "taskkill /F /PID %d >NUL 2>&1" h.pid))
     else Unix.kill h.pid Sys.sigkill
   with _ -> ());
  (try Unix.close h.r_fd with _ -> ());
  (try close_out_noerr h.oc with _ -> ());
  try ignore (Unix.waitpid [] h.pid) with _ -> ()

let read_response reader =
  match Protocol.read_line reader ~timeout:(-1.0) with
  | `Closed | `Idle -> None
  | `Line line -> (
      match Protocol.split (String.trim line) with
      | kind :: _id :: len :: _ -> (
          match Protocol.read_bytes reader (int_of_string len) with
          | Some body -> Some (kind, body)
          | None -> None)
      | _ -> None)

let read_response_with_timeout reader timeout =
  let mu = Mutex.create () in
  let cond = Condition.create () in
  let done_ = ref false in
  let res = ref None in
  ignore
    (Thread.create
       (fun () ->
         let r = try read_response reader with _ -> None in
         Mutex.lock mu;
         if not !done_ then (
           res := r;
           done_ := true;
           Condition.signal cond);
         Mutex.unlock mu)
       ());
  let deadline = Unix.gettimeofday () +. timeout in
  ignore
    (Thread.create
       (fun () ->
         let rec wait () =
           Mutex.lock mu;
           let finished = !done_ in
           Mutex.unlock mu;
           if not finished then
             let rem = deadline -. Unix.gettimeofday () in
             if rem <= 0. then (
               Mutex.lock mu;
               if not !done_ then (
                 done_ := true;
                 Condition.signal cond);
               Mutex.unlock mu)
             else (
               Thread.delay (min 0.05 rem);
               wait ())
         in
         wait ())
       ());
  Mutex.lock mu;
  while not !done_ do
    Condition.wait cond mu
  done;
  let r = !res in
  Mutex.unlock mu;
  r

let eval_on h ~timeout ~deg src =
  try
    Protocol.frame h.oc
      (Printf.sprintf "EVAL 0 %d %s %d"
         (int_of_float (timeout *. 1000.)) (string_of_float deg) (String.length src))
      src;
    h.evals <- h.evals + 1;
    if Sys.win32 then read_response_with_timeout h.reader timeout
    else
      match Unix.select [ h.r_fd ] [] [] timeout with
      | [], _, _ -> None
      | _ -> read_response h.reader
  with _ -> None

let worker_binary () =
  let dir = Filename.dirname Sys.executable_name in
  let native = Filename.concat dir "worker.exe" in
  let bc_exe = Filename.concat dir "worker.bc.exe" in
  if Sys.file_exists native then native
  else if Sys.file_exists bc_exe then bc_exe
  else Filename.concat dir "worker.bc"

let () =
  set_binary_mode_in stdin true;
  set_binary_mode_out stdout true;
  let libdir = Sys.argv.(1) in
  let stdlib = Filename.concat libdir "stdlib" in
  if Sys.file_exists stdlib then (
    Unix.putenv "OCAMLLIB" stdlib;
    Unix.putenv "CAMLLIB" stdlib);
  let pool_size = if Array.length Sys.argv > 2 then int_of_string Sys.argv.(2) else 2 in
  let max_evals = if Array.length Sys.argv > 3 then int_of_string Sys.argv.(3) else 200 in
  let bin = worker_binary () in
  let cpu = 5 in

  let workers = Array.init pool_size (fun _ -> spawn ~bin ~libdir ~cpu) in
  let rr = ref 0 in
  let transition_to_retired i h =
    workers.(i) <- Retired h;
    dispose_handle h;
    workers.(i) <- Dead;
    workers.(i) <- spawn ~bin ~libdir ~cpu
  in
  let transition_to_dead i =
    match workers.(i) with
    | Ready h | Retired h ->
        dispose_handle h;
        workers.(i) <- Dead
    | Dead -> ()
  in
  let transition_to_dead_and_respawn i =
    transition_to_dead i;
    workers.(i) <- spawn ~bin ~libdir ~cpu
  in
  let dispose_all () =
    for i = 0 to pool_size - 1 do
      transition_to_dead i
    done
  in
  let stopping = ref false in
  let shutdown () =
    if not !stopping then (
      stopping := true;
      dispose_all ();
      exit 0)
  in
  at_exit dispose_all;
  let on_signal _ = shutdown () in
  let signals =
    if Sys.win32 then [ Sys.sigint ] else [ Sys.sigterm; Sys.sigint; Sys.sighup ]
  in
  List.iter (fun s -> Sys.set_signal s (Sys.Signal_handle on_signal)) signals;

  let rec loop () =
    match Protocol.read_header stdin with
    | None -> shutdown ()
    | Some line -> (
        match Protocol.split line with
        | [ "PING" ] ->
            Protocol.frame stdout "PONG" "";
            loop ()
        | [ "SHUTDOWN" ] -> shutdown ()
        | "EVAL" :: id :: deadline :: rest -> (
            let deg, len =
              match rest with
              | deg :: len :: _ -> (float_of_string_opt deg, int_of_string_opt len)
              | len :: _ -> (Some 15., int_of_string_opt len)
              | [] -> (Some 15., None)
            in
            match (deg, int_of_string_opt deadline, len) with
            | Some deg, Some d, Some n when n >= 0 ->
                let src = Protocol.read_exact stdin n in
                let i = !rr in
                rr := (!rr + 1) mod pool_size;
                (match workers.(i) with
                | Ready h when h.evals >= max_evals -> transition_to_retired i h
                | Retired _ | Dead -> transition_to_dead_and_respawn i
                | Ready _ -> ());
                (match workers.(i) with
                | Ready h ->
                    let timeout = (float_of_int d /. 1000.) +. 1.0 in
                    (match eval_on h ~timeout ~deg src with
                    | Some (kind, payload) -> Protocol.reply stdout kind id payload
                    | None ->
                        transition_to_dead_and_respawn i;
                        Protocol.reply stdout "ERR" id
                          (Host.diagnostic ~phase:"timeout"
                             ~message:"worker exceeded its deadline and was replaced"))
                | Retired _ | Dead ->
                    transition_to_dead_and_respawn i;
                    Protocol.reply stdout "ERR" id
                      (Host.diagnostic ~phase:"worker"
                         ~message:"worker unavailable"));
                loop ()
            | _ ->
                Protocol.reply stdout "BAD" "0" "";
                loop ())
        | _ ->
            Protocol.frame stdout "BAD 0" "";
            loop ())
  in
  loop ()
