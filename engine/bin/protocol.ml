let read_exact ic n = if n <= 0 then "" else really_input_string ic n

let frame oc header payload =
  output_string oc header;
  output_char oc '\n';
  output_string oc payload;
  flush oc

let reply oc kind id payload =
  frame oc (Printf.sprintf "%s %s %d" kind id (String.length payload)) payload

let read_header ic = try Some (input_line ic) with End_of_file -> None

let split line = String.split_on_char ' ' line |> List.filter (fun s -> s <> "")
