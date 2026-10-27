let fmt = Format.std_formatter

let buf = Buffer.create 512
let err_fmt = Format.formatter_of_buffer buf

exception Timeout

let timed_out = ref false

let eval_phrase phr = Toploop.execute_phrase false err_fmt phr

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

let init ~libdir =
  if not (Toploop.prepare fmt ()) then failwith "toplevel initialization failed";
  Toploop.set_paths ();
  let add_directory path =
    if Sys.file_exists path then
      ignore (parse_and_eval (Printf.sprintf "#directory %S" path))
  in
  add_directory (Filename.concat libdir "stdlib");
  add_directory libdir;
  add_directory (libdir ^ "/.openvcad.objs/byte");
  if not (parse_and_eval {|#load "openvcad.cma"|}) then failwith "loading openvcad.cma failed"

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
