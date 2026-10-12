(* The pool supervisor (ADR-0003 sandboxing).

   The embedded toplevel has no in-language sandbox: a Model can reach
   [Sys.command], the filesystem and [Marshal]. So workers run in separate
   processes under OS resource limits and a wall-clock deadline, and a worker
   that hangs or dies is killed and replaced. Workers are warm — the DSL is
   loaded once per worker — and recycled after a bounded number of edits so the
   toplevel's shadowed bindings do not accumulate forever.

   Client protocol (stdin/stdout, same framing as Protocol):

     EVAL <id> <deadline_ms> [<deg>] <len>\n<model source>  -> OK|ERR <id> <len>\n<json>
     PING                                            -> PONG
     SHUTDOWN

   The optional <deg> is the tessellation tolerance the caller wants (CONTEXT.md,
   *Tessellation quality*); omitted means the preview default. It is forwarded to
   the worker unchanged. *)

   usage: serve <libdir> [pool-size] [max-evals-per-worker] *)

type worker = { pid : int; ic : in_channel; oc : out_channel; mutable evals : int }

let spawn ~bin ~libdir ~cpu =
  let i_r, i_w = Unix.pipe () in
  let o_r, o_w = Unix.pipe () in
  (* ulimit gives OS-enforced CPU and file-size caps. macOS has no settable
     address-space limit (so memory is unenforced), and RLIMIT_NPROC (-u) is
     per-user — capping it here makes `fork` fail in a busy session, so it is
     deliberately not set. *)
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

(* Send one edit, wait up to [timeout] seconds for the reply header, then read
   the payload. None means the worker did not answer in time (it is hung). *)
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

let () =
  let libdir = Sys.argv.(1) in
  let pool_size = if Array.length Sys.argv > 2 then int_of_string Sys.argv.(2) else 2 in
  let max_evals = if Array.length Sys.argv > 3 then int_of_string Sys.argv.(3) else 200 in
  let bin = Filename.concat (Filename.dirname Sys.executable_name) "worker.bc" in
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
