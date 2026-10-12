(* The warm worker (ADR-0003 sandboxing): a long-lived Engine process that
   loads the Modelling DSL once and then evaluates Model after Model without
   re-initializing. It is deliberately isolated — the pool supervisor runs it in
   its own process under OS resource limits, and never trusts it to be well
   behaved. It also self-times each edit with an interval timer so a runaway
   Model is caught here rather than only by the supervisor's backstop.

     usage: worker <libdir> *)

let () =
  let libdir = Sys.argv.(1) in
  Host.init ~libdir;

  (* A Model can loop forever; ARM a one-shot timer per edit and turn SIGALRM
     into an exception the evaluator catches. *)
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

  let rec loop () =
    match Protocol.read_header stdin with
    | None -> ()
    | Some line -> (
        match Protocol.split line with
        | [ "PING" ] ->
            Protocol.frame stdout "PONG" "";
            loop ()
        | [ "QUIT" ] -> ()
        | "EVAL" :: _id :: deadline :: rest ->
            (* rest is [deg; len] (Shell) or [len] (older callers, e.g. the
               pool smoke test); a missing deg means the default preview. *)
            let deg, len =
              match rest with
              | deg :: len :: _ -> (float_of_string deg, int_of_string len)
              | len :: _ -> (15., int_of_string len)
              | [] -> (15., 0)
            in
            let src = Protocol.read_exact stdin len in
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
            loop ()
        | _ ->
            Protocol.reply stdout "BAD" "0" "";
            loop ())
  in
  loop ()
