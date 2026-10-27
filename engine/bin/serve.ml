type worker = { pid : int; ic : in_channel; oc : out_channel; mutable evals : int }

let spawn ~bin ~libdir ~cpu =
  let i_r, i_w = Unix.pipe () in
  let o_r, o_w = Unix.pipe () in
  let cmd =
    Printf.sprintf "ulimit -t %d -f %d; exec %s %s" cpu 200000
      (Filename.quote bin) (Filename.quote libdir)
  in
  let pid = Unix.create_process "/bin/sh" [| "/bin/sh"; "-c"; cmd |] i_r o_w Unix.stderr in
  Unix.close i_r;
  Unix.close o_w;
  { pid; ic = Unix.in_channel_of_descr o_r; oc = Unix.out_channel_of_descr i_w; evals = 0 }

let dispose w =
  (try close_in_noerr w.ic with _ -> ());
  (try close_out_noerr w.oc with _ -> ());
  (try Unix.kill w.pid Sys.sigkill with _ -> ());
  try ignore (Unix.waitpid [] w.pid) with _ -> ()

let eval_on w ~timeout ~deg src =
  Protocol.frame w.oc
    (Printf.sprintf "EVAL 0 %d %s %d"
       (int_of_float (timeout *. 1000.)) (string_of_float deg) (String.length src))
    src;
  w.evals <- w.evals + 1;
  let fd = Unix.descr_of_in_channel w.ic in
  match Unix.select [ fd ] [] [] timeout with
  | [], _, _ -> None
  | _ -> (
      match Protocol.read_header w.ic with
      | None -> None
      | Some line -> (
          match Protocol.split line with
          | kind :: _id :: len :: _ -> Some (kind, Protocol.read_exact w.ic (int_of_string len))
          | _ -> None))

let worker_binary () =
  let dir = Filename.dirname Sys.executable_name in
  let native = Filename.concat dir "worker.exe" in
  if Sys.file_exists native then native else Filename.concat dir "worker.bc"

let () =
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
  let replace i =
    dispose workers.(i);
    workers.(i) <- spawn ~bin ~libdir ~cpu
  in
  let shutdown () =
    Array.iter dispose workers;
    exit 0
  in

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
                if workers.(i).evals >= max_evals then replace i;
                let timeout = (float_of_int d /. 1000.) +. 1.0 in
                (match eval_on workers.(i) ~timeout ~deg src with
                | Some (kind, payload) -> Protocol.reply stdout kind id payload
                | None ->
                    replace i;
                    Protocol.reply stdout "ERR" id
                      (Host.diagnostic ~phase:"timeout"
                         ~message:"worker exceeded its deadline and was replaced"));
                loop ()
            | _ ->
                Protocol.reply stdout "BAD" "0" "";
                loop ())
        | _ ->
            Protocol.frame stdout "BAD 0" "";
            loop ())
  in
  loop ()
