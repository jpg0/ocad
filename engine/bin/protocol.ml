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

type reader = { fd : Unix.file_descr; mutable pending : string }

let reader fd = { fd; pending = "" }

let rec pull r ~timeout =
  let read_once () =
    let bytes = Bytes.create 65536 in
    match Unix.read r.fd bytes 0 (Bytes.length bytes) with
    | 0 -> `Closed
    | n ->
        r.pending <- r.pending ^ Bytes.sub_string bytes 0 n;
        `Arrived
  in
  try
    if Sys.win32 then read_once ()
    else
      match Unix.select [ r.fd ] [] [] timeout with
      | [], _, _ -> `Idle
      | _ -> read_once ()
  with
  | Unix.Unix_error (Unix.EINTR, _, _) -> pull r ~timeout
  | Unix.Unix_error ((Unix.EPIPE | Unix.ECONNRESET), _, _) -> `Closed

let rec read_line r ~timeout =
  match String.index_opt r.pending '\n' with
  | Some i ->
      let line = String.sub r.pending 0 i in
      r.pending <- String.sub r.pending (i + 1) (String.length r.pending - i - 1);
      `Line line
  | None -> (
      match pull r ~timeout with
      | `Arrived -> read_line r ~timeout
      | `Idle -> `Idle
      | `Closed -> `Closed)

let rec read_bytes r n =
  if String.length r.pending >= n then (
    let bytes = String.sub r.pending 0 n in
    r.pending <- String.sub r.pending n (String.length r.pending - n);
    Some bytes)
  else
    match pull r ~timeout:(-1.) with
    | `Arrived -> read_bytes r n
    | `Idle | `Closed -> None
