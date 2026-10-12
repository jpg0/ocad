(* One-shot Engine: flatten a single Model and print its request (or a
   diagnostic). The warm [worker]/[serve] are the real thing; this stays for
   scripts and debugging. *)

let () =
  match Array.to_list Sys.argv with
  | _ :: libdir :: model :: _ -> (
      Host.init ~libdir;
      match Host.eval_model (Host.read_file model) with
      | Ok json ->
          print_string json;
          print_newline ()
      | Error diag ->
          prerr_endline diag;
          exit 1)
  | _ ->
      prerr_endline "usage: engine <libdir> <model.ml>";
      exit 2
