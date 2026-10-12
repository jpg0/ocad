(* The Engine spike (ADR-0003).

   Embeds the OCaml toplevel, evaluates a Model written in the Modelling DSL,
   and emits a Geometry-tree request on stdout — the exact value the Kernel
   (crates/kernel-host) already consumes.

   Pipeline: dsl.ml (prelude) -> toplevel env
             model.ml           -> __model (a root node id)
             json_of_request    -> stdout

   This is one-shot. The settled Engine keeps a warm toplevel and evaluates on
   each edit; the shape is the same, only the loop differs. *)

let fmt = Format.std_formatter

let () =
  if not (Toploop.prepare fmt ()) then (
    prerr_endline "engine: toplevel initialization failed";
    exit 1)

let eval_phrase phr = ignore (Toploop.execute_phrase false fmt phr)

(* The toplevel lexer auto-inserts `;;` between phrases, but not at end of
   input, so we always terminate the stream ourselves. *)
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

let eval_file path = eval_source (read_file path)

let get_int name = (Obj.obj (Toploop.getvalue name) : int)
let get_string name = (Obj.obj (Toploop.getvalue name) : string)

let run () =
  if Array.length Sys.argv < 3 then (
    prerr_endline "usage: engine <dsl.ml> <model.ml>";
    exit 2);
  let dsl = Sys.argv.(1) and model = Sys.argv.(2) in

  (* 1. Load the DSL prelude into the toplevel environment. *)
  eval_file dsl;

  (* 2. Evaluate the Model, binding its root node id. *)
  eval_source (Printf.sprintf "let __model = (%s)" (read_file model));
  let root = get_int "__model" in

  (* 3. Serialize the reached subgraph as a Kernel request. *)
  eval_source (Printf.sprintf "let __json = json_of_request %d 15.0" root);
  print_string (get_string "__json");
  print_newline ()

let () =
  try run () with
  | Syntaxerr.Error e ->
      let loc = Syntaxerr.location_of_error e in
      Printf.eprintf "engine: syntax error at line %d\n" loc.loc_start.pos_lnum;
      exit 2
