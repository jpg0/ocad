# OCAD Manyfold Plugin

Rails engine plugin for Manyfold v0.146+ that registers `.ocad` and `.ml` source files as a first-class model media type, converts them to STL or STEP via `ocad-web`, and adds **Open in OCAD** links.

## Plugin Layout

- `config/initializers/ocad_media_type.rb` registers `text/x-ocad` (`:ocad`) with `additional_extensions: ["ml"]` and `category: :model`.
- `app/lib/file_handlers/ocad.rb` handles `.ocad`/`.ml` conversion to STL and STEP via `ocad-web`, forwarding sibling `.step`/`.stp` files from the model directory as companions so imported STEP geometry resolves during evaluation.
- `app/lib/file_handlers/ocad_editor.rb` generates **Open in OCAD** deep links (`/?manyfold=<id>&file=<name>`) pointing at `ocad-web`.
- `lib/ocad_manyfold/client.rb` implements the HTTP client for `ocad-web` export requests, auth header forwarding, tessellation settings, and timeouts.
- `config/locales/en.yml` defines UI strings for the plugin handlers and links.

## Environment Variables

| Variable | Default | Purpose |
| --- | --- | --- |
| `OCAD_API_URL` | `http://ocad-web:3000` | Base URL the plugin calls for `.ocad` → STL/STEP conversion |
| `OCAD_WEB_URL` | `http://localhost:3000` | Browser-reachable `ocad-web` URL used for **Open in OCAD** links |
| `OCAD_AUTH_TOKEN` | empty | Optional bearer token sent in export requests to `ocad-web` |
| `OCAD_TESSELLATION_DEG` | `5.0` | Angular tessellation deflection in degrees for STL export |
| `OCAD_EXPORT_TIMEOUT` | plugin default | HTTP read timeout for conversion requests to `ocad-web` |

## Pairing with `ocad-web`

In `docker-compose.yml`, the `manyfold` profile mounts this directory read-only at `/plugins/ocad` with `PLUGINS_PATH=/plugins` and passes `OCAD_API_URL`, `OCAD_WEB_URL`, `OCAD_AUTH_TOKEN`, and `OCAD_TESSELLATION_DEG`. Set `MANYFOLD_OCAD_MIME=text/x-ocad` on `ocad-web` (the default in `docker-compose.yml`) so uploaded `.ocad` and `.ml` files match the registered MIME type.

## Running Tests

```sh
ruby test/ocad_manyfold_test.rb
```
