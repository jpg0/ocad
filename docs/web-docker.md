# OCAD Web (Docker)

Run `ocad-web`, the OCaml bytecode Engine, `ocad-mcp`, Claude Code, and PancakeSlicer together with Docker Compose.

## Quickstart

```sh
docker compose up --build
```

Open `http://localhost:3000`.

- Workspace files are persisted in the `ocad_workspace` volume (`/workspace`).
- App state and Claude credentials are persisted in the `ocad_data` volume (`/data`).
- PancakeSlicer runs on the internal Compose network only (no published host port) and is proxied by `ocad-web` under `/slicer/`.
- Health endpoint: `http://localhost:3000/api/health`.

## Environment Variables

| Variable | Default | Purpose |
| --- | --- | --- |
| `OCAD_LISTEN` | `0.0.0.0:3000` | Listen address inside the container |
| `OCAD_WORKSPACE_DIR` | `/workspace` | Workspace root for `.ocad` and `.ml` files |
| `OCAD_DATA_DIR` | `/data` | Persistent app state directory |
| `OCAD_STATIC_DIR` | `/app/web` | Built frontend assets directory |
| `OCAD_ENGINE` | `/app/engine/serve.bc.exe` | OCaml bytecode pool supervisor |
| `OCAD_LIB` | `/app/engine/lib` | OCaml library and stdlib `.cmi` directory |
| `OCAD_MCP` | `/app/bin/ocad-mcp` | MCP server binary used by Claude Code |
| `HOME` | `/data/claude-home` | Persists Claude Code login state in `ocad_data` |
| `OCAD_AUTH_TOKEN` | empty | Optional bearer/auth token protecting `ocad-web` |
| `OCAD_MAX_CONCURRENT_EXPORTS` | `2` | Maximum concurrent geometry exports on `ocad-web` |
| `ANTHROPIC_API_KEY` | empty | API key for Claude Code (optional if using `claude login`) |
| `PANCAKE_URL` | `http://pancakeslicer:6868` | Upstream PancakeSlicer URL for `/slicer/` proxy |
| `PANCAKE_TOKEN` | empty | Shared bearer token passed to both `ocad-web` and `pancakeslicer` |
| `BAMBUDDY_URL` | empty | Browser-reachable Bambuddy URL embedded in the **Print** tab |
| `MANYFOLD_URL` | empty | Base URL of your Manyfold instance (optional) |
| `MANYFOLD_CLIENT_ID` | empty | Manyfold Doorkeeper OAuth2 client ID |
| `MANYFOLD_CLIENT_SECRET` | empty | Manyfold Doorkeeper OAuth2 client secret |
| `MANYFOLD_OCAD_MIME` | `text/x-ocad` | MIME type used for `.ocad` and `.ml` uploads |
| `MANYFOLD_SECRET_KEY_BASE` | `change-me-in-production` | Rails secret key base for the `manyfold` profile |

## Claude Authentication

Choose either method:

1. **API key**: set `ANTHROPIC_API_KEY` in your shell or `.env` file before running `docker compose up --build`.
2. **Interactive login**: start the stack, then run:
   ```sh
   docker compose exec ocad-web claude login
   ```
   Because `HOME` is `/data/claude-home`, credentials persist in the `ocad_data` volume across container restarts.

## PancakeSlicer & LAN Printers

`pancakeslicer` is configured with:

- `ORCA_WEB_BASE_PATH=/slicer` so `ocad-web` can reverse-proxy it same-origin at `/slicer/`.
- `ORCA_WEB_TRUSTED_PROXIES=172.16.0.0/12` to trust forwarded headers from the Docker bridge network.
- `ORCA_WEB_PRINTER_NETWORK=lan` to allow connecting to printers on your local network.
- `ORCA_WEB_BEARER_TOKEN=${PANCAKE_TOKEN:-}` to match `PANCAKE_TOKEN` in `ocad-web`.

No PancakeSlicer port is published to the host. On Docker Desktop (macOS/Windows) or strict Linux firewalls, verify outbound LAN routing from the container network if your printer uses link-local discovery or direct LAN IPs.

## Bambuddy (Print Tab)

Bambuddy does not support a subpath deployment, so the **Print** tab embeds it directly from its own origin using `BAMBUDDY_URL` (for example, `https://bambuddy.example.com` or `http://192.168.1.20:8000`).

To allow iframe embedding, set `TRUSTED_FRAME_ORIGINS` on your Bambuddy container to your `ocad-web` origin (for example, `TRUSTED_FRAME_ORIGINS=http://localhost:3000`). If `ocad-web` is served over HTTPS, `BAMBUDDY_URL` must also use HTTPS to avoid browser mixed-content blocking.

## Manyfold Integration (Optional Profile)

Start the stack with the `manyfold` profile:

```sh
docker compose --profile manyfold up -d
```

Manyfold is served at `http://localhost:3214` with `MULTIUSER=enabled` and mounts `./deploy/manyfold-plugin` read-only at `/plugins/ocad` so `.ocad` and `.ml` files register as `text/x-ocad`. See [deploy/manyfold-plugin/README.md](../deploy/manyfold-plugin/README.md) for plugin details.

The `manyfold` service receives:

- `OCAD_API_URL` (`http://ocad-web:3000`): internal URL the plugin calls to convert `.ocad`/`.ml` source files to STL or STEP.
- `OCAD_WEB_URL` (`http://localhost:3000` by default): browser-reachable `ocad-web` base URL used for **Open in OCAD** links (`/?manyfold=<id>&file=<name>`).
- `OCAD_AUTH_TOKEN` (empty by default): optional bearer token forwarded to `ocad-web` when authentication is enabled.
- `OCAD_TESSELLATION_DEG` (`5.0` by default): angular deflection in degrees used for STL conversion.

During conversion (`.ocad` → STL/STEP), sibling `.step`/`.stp` files in the same model directory are forwarded as companions to `ocad-web` so models referencing imported STEP geometry evaluate cleanly.

To connect `ocad-web` to Manyfold:

1. Open Manyfold (`http://localhost:3214`), sign in as an admin, and create a Doorkeeper OAuth2 application (under **OAuth Applications**).
2. Grant the application scopes: `read`, `write`, `upload`.
3. Set the redirect URI to match your `ocad-web` callback URL.
4. Set `MANYFOLD_URL`, `MANYFOLD_CLIENT_ID`, `MANYFOLD_CLIENT_SECRET`, and optionally `MANYFOLD_OCAD_MIME=text/x-ocad` in your `.env` file.
5. Recreate `ocad-web`:
   ```sh
   docker compose up -d ocad-web
   ```
