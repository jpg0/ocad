(* Shared toplevel host: initialize the embedded toplevel, load the Modelling
   DSL library, and evaluate a Model into a Geometry-tree request.

   Used by the one-shot [engine], the warm [worker], and (indirectly) the pool
   [serve]. Diagnostics are captured as JSON with a phase and a location, so a
   callers (the Shell, later) can render them uniformly. *)

let fmt = Format.std_formatter

(* Toplevel diagnostics are captured here rather than printed. *)
let buf = Buffer.create 512
let err_fmt = Format.formatter_of_buffer buf

exception Timeout

(* The toplevel's [execute_phrase] catches exceptions raised by user code and
   returns false, so a timeout never reaches a [with Timeout] handler. The
   signal handler sets this flag as well as raising, and [eval_model] checks it. *)
let timed_out = ref false

let eval_phrase phr = Toploop.execute_phrase false err_fmt phr

(* Evaluate source as phrases, terminating explicitly: this OCaml inserts `;;`
   between phrases but not at end of input. Returns false if a phrase failed. *)
let parse_and_eval source =
  let lexbuf = Lexing.from_string (source ^ "\n;;\n") in
  let ok = ref true in
  (try
     while true do
       let phr = !Toploop.parse_toplevel_phrase lexbuf in
       if not (eval_phrase phr) then ok := false
     done
   with End_of_file -> ());
  !ok

let json_escape s =
  let b = Buffer.create (String.length s + 8) in
  String.iter
    (fun c ->
      match c with
      | '"' -> Buffer.add_string b "\\\""
      | '\\' -> Buffer.add_string b "\\\\"
      | '\n' -> Buffer.add_string b "\\n"
      | '\r' -> Buffer.add_string b "\\r"
      | '\t' -> Buffer.add_string b "\\t"
      | c when Char.code c < 0x20 -> Buffer.add_string b (Printf.sprintf "\\u%04x" (Char.code c))
      | c -> Buffer.add_char b c)
    s;
  Buffer.contents b

let diagnostic ~phase ~message =
  Printf.sprintf {|{"ok":false,"phase":"%s","message":"%s"}|} (json_escape phase)
    (json_escape message)

let read_file path =
  let ic = open_in_bin path in
  let n = in_channel_length ic in
  let s = really_input_string ic n in
  close_in ic;
  s

(* Initialize once per process: this is the expensive part a warm worker pays
   exactly once. *)
let init ~libdir =
  if not (Toploop.prepare fmt ()) then failwith "toplevel initialization failed";
  Toploop.set_paths ();
  ignore (parse_and_eval (Printf.sprintf "#directory %S" libdir));
  ignore (parse_and_eval (Printf.sprintf "#directory %S" (libdir ^ "/.openvcad.objs/byte")));
  if not (parse_and_eval {|#load "openvcad.cma"|}) then failwith "loading openvcad.cma failed"

(* Evaluate a Model, returning the request JSON or a diagnostic JSON. A failed
   edit is rolled back (Btype.backtrack) so it cannot corrupt the warm env.
   [deg] is the per-request tessellation tolerance in degrees (CONTEXT.md,
   *Tessellation quality*): the caller picks preview (coarse) or export (fine). *)
let eval_model ?(deg = 15.) source =
  Buffer.clear buf;
  timed_out := false;
  let snap = Btype.snapshot () in
  match
    (try
       if
         not
           (parse_and_eval (Printf.sprintf "let __model = let open Openvcad in (%s)" source))
       then `Phase "eval"
       else if
         not
           (parse_and_eval
              (Printf.sprintf "let __json = Openvcad.to_request ~deg:%s __model"
                 (string_of_float deg)))
       then `Phase "flatten"
       else `Ok
     with
    | Syntaxerr.Error e ->
        let loc = Syntaxerr.location_of_error e in
        Buffer.add_string buf (Printf.sprintf "syntax error at line %d" loc.loc_start.pos_lnum);
        `Phase "parse"
    | Timeout -> Buffer.add_string buf "evaluation timed out"; `Phase "timeout"
    | Typecore.Error _ as exn ->
        Buffer.clear buf;
        Location.report_exception err_fmt exn;
        `Phase "typecheck"
    | exn ->
        Buffer.clear buf;
        Location.report_exception err_fmt exn;
        `Phase "error")
  with
  | `Ok -> Ok (Obj.obj (Toploop.getvalue "__json") : string)
  | `Phase phase ->
      Format.pp_print_flush err_fmt ();
      Btype.backtrack snap;
      if !timed_out then
        Error (diagnostic ~phase:"timeout" ~message:"evaluation timed out")
      else Error (diagnostic ~phase ~message:(Buffer.contents buf))
