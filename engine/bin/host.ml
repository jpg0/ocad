let fmt = Format.std_formatter

let buf = Buffer.create 512
let err_fmt = Format.formatter_of_buffer buf

exception Timeout

let timed_out = ref false

type eval_phase =
  | Parse
  | Typecheck
  | Eval
  | Flatten

type eval_error =
  | Phase_error of eval_phase * string
  | Timeout_error
  | Generic_error of string

type eval_state =
  | Init of string
  | Parsed of Parsetree.toplevel_phrase list
  | Evaluated
  | Flattened of string

type eval_context = {
  deg : float;
  snapshot : Types.snapshot;
}

let string_of_eval_phase = function
  | Parse -> "parse"
  | Typecheck -> "typecheck"
  | Eval -> "eval"
  | Flatten -> "flatten"

let eval_phrase phr = Toploop.execute_phrase false err_fmt phr

let eval_phrases phrases =
  let rec loop = function
    | [] -> true
    | phr :: rest ->
        if eval_phrase phr then loop rest
        else false
  in
  loop phrases

let parse_phrases source =
  let lexbuf = Lexing.from_string (source ^ "\n;;\n") in
  let rec loop acc =
    match
      try Some (!Toploop.parse_toplevel_phrase lexbuf)
      with End_of_file -> None
    with
    | None -> List.rev acc
    | Some phr -> loop (phr :: acc)
  in
  loop []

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

let format_error = function
  | Phase_error (phase, message) ->
      diagnostic ~phase:(string_of_eval_phase phase) ~message
  | Timeout_error ->
      diagnostic ~phase:"timeout" ~message:"evaluation timed out"
  | Generic_error message ->
      diagnostic ~phase:"error" ~message

let cleanup snapshot =
  Format.pp_print_flush err_fmt ();
  Btype.backtrack snapshot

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

let step ctx state =
  match state with
  | Init source ->
      (try
         let phrases =
           parse_phrases
             (Printf.sprintf "let __model = let open Openvcad in (%s)" source)
         in
         Ok (Parsed phrases)
       with
      | Syntaxerr.Error e ->
          let loc = Syntaxerr.location_of_error e in
          Buffer.clear buf;
          Buffer.add_string buf
            (Printf.sprintf "syntax error at line %d" loc.loc_start.pos_lnum);
          Error (Phase_error (Parse, Buffer.contents buf))
      | Timeout -> Error Timeout_error
      | exn ->
          Buffer.clear buf;
          Location.report_exception err_fmt exn;
          Format.pp_print_flush err_fmt ();
          Error (Generic_error (Buffer.contents buf)))
  | Parsed phrases ->
      (try
         if not (eval_phrases phrases) then (
           Format.pp_print_flush err_fmt ();
           Error (Phase_error (Eval, Buffer.contents buf)))
         else
           Ok Evaluated
       with
      | Typecore.Error _ as exn ->
          Buffer.clear buf;
          Location.report_exception err_fmt exn;
          Format.pp_print_flush err_fmt ();
          Error (Phase_error (Typecheck, Buffer.contents buf))
      | Timeout -> Error Timeout_error
      | exn ->
          Buffer.clear buf;
          Location.report_exception err_fmt exn;
          Format.pp_print_flush err_fmt ();
          Error (Generic_error (Buffer.contents buf)))
  | Evaluated ->
      (try
         let flatten_cmd =
           Printf.sprintf "let __json = Openvcad.to_request ~deg:%s __model"
             (string_of_float ctx.deg)
         in
         if not (parse_and_eval flatten_cmd) then (
           Format.pp_print_flush err_fmt ();
           Error (Phase_error (Flatten, Buffer.contents buf)))
         else
           let json = (Obj.obj (Toploop.getvalue "__json") : string) in
           Ok (Flattened json)
       with
      | Timeout -> Error Timeout_error
      | exn ->
          Buffer.clear buf;
          Location.report_exception err_fmt exn;
          Format.pp_print_flush err_fmt ();
          Error (Generic_error (Buffer.contents buf)))
  | Flattened _ -> invalid_arg "Host.step: Flattened is terminal"

let run_eval ctx initial_state =
  Buffer.clear buf;
  timed_out := false;
  let rec loop state =
    match state with
    | Flattened json -> Ok json
    | current ->
        (match step ctx current with
        | Ok next_state -> loop next_state
        | Error err ->
            cleanup ctx.snapshot;
            if !timed_out then
              Error (diagnostic ~phase:"timeout" ~message:"evaluation timed out")
            else
              Error (format_error err))
  in
  try loop initial_state
  with exn ->
    cleanup ctx.snapshot;
    if !timed_out then
      Error (diagnostic ~phase:"timeout" ~message:"evaluation timed out")
    else (
      Buffer.clear buf;
      Location.report_exception err_fmt exn;
      Format.pp_print_flush err_fmt ();
      Error (diagnostic ~phase:"error" ~message:(Buffer.contents buf)))

let eval_model ?(deg = 15.) source =
  let ctx = { deg; snapshot = Btype.snapshot () } in
  run_eval ctx (Init source)
