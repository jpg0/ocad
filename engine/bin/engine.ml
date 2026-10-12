(* The Engine (ADR-0003).

   Embeds the OCaml toplevel, loads the compiled Modelling DSL library, and
   evaluates a Model — then emits the Geometry-tree request the Kernel
   consumes. The Engine does not link the DSL statically: it dynlinks
   [openvcad.cma] into the toplevel, so the Model's OCaml is checked against the
   real [openvcad.cmi] interface.

     usage: engine <libdir> <model.ml>

   [libdir] is the dune build directory holding openvcad.cma (and the
   .openvcad.objs/byte directory holding openvcad.cmi). This is one-shot; the
   settled Engine keeps a warm toplevel. *)

let fmt = Format.std_formatter

let () =
  if not (Toploop.prepare fmt ()) then (
    prerr_endline "engine: toplevel initialization failed";
    exit 1)

let eval_phrase phr = ignore (Toploop.execute_phrase false fmt phr)

(* The toplevel lexer auto-inserts `;;` between phrases but not at end of input,
   so we terminate the stream ourselves. *)
let parse_stream lexbuf =
  try
    while true do
      eval_phrase (!Toploop.parse_toplevel_phrase lexbuf)
    done
  with End_of_file -> ()

let eval_source src = parse_stream (Lexing.from_string (src ^ "\n;;\n"))

let read_file path =
  let ic = open_in_bin path in
  let n = in_channel_length ic in
  let s = really_input_string ic n in
  close_in ic;
  s

let get_string name = (Obj.obj (Toploop.getvalue name) : string)

let run () =
  match Array.to_list Sys.argv with
  | _ :: libdir :: model :: _ ->
      Toploop.set_paths ();
      (* Put the .cma and its .cmi on the load path, then load the library. *)
      eval_source (Printf.sprintf "#directory %S" libdir);
      eval_source (Printf.sprintf "#directory %S" (libdir ^ "/.openvcad.objs/byte"));
      eval_source {|#load "openvcad.cma"|};
      (* Evaluate the Model with the DSL in scope, then flatten it. *)
      eval_source
        (Printf.sprintf "let __model = let open Openvcad in (%s)" (read_file model));
      eval_source "let __json = Openvcad.to_request __model";
      print_string (get_string "__json");
      print_newline ()
  | _ ->
      prerr_endline "usage: engine <libdir> <model.ml>";
      exit 2

let () =
  try run () with
  | Syntaxerr.Error e ->
      let loc = Syntaxerr.location_of_error e in
      Printf.eprintf "engine: syntax error at line %d\n" loc.loc_start.pos_lnum;
      exit 2
  | exn ->
      prerr_endline ("engine: " ^ Printexc.to_string exn);
      exit 2
