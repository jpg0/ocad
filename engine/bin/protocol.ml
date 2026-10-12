(* Length-prefixed framing for the Engine protocols. Binary-safe and free of a
   JSON dependency: a header line, then exactly that many payload bytes.

     <KIND> [<args>...] <len>\n
     <payload>

   Kind [EVAL] carries a Model source and is answered with [OK] (a request
   JSON) or [ERR] (a diagnostic JSON). [PING]/[PONG] and [QUIT]/[SHUTDOWN] are
   control. *)

let read_exact ic n = if n <= 0 then "" else really_input_string ic n

let frame oc header payload =
  output_string oc header;
  output_char oc '\n';
  output_string oc payload;
  flush oc

(* A framed reply: "KIND <id> <len>\n<payload>". *)
let reply oc kind id payload =
  frame oc (Printf.sprintf "%s %s %d" kind id (String.length payload)) payload

(* Read one header line, or None at EOF. *)
let read_header ic = try Some (input_line ic) with End_of_file -> None

let split line = String.split_on_char ' ' line |> List.filter (fun s -> s <> "")
