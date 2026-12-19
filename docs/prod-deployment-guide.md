# Production Deployment Guide: 192.168.1.16

This guide details how to deploy OCAD web-only on `192.168.1.16` using the same rootless self-hosted GitHub Actions runner pattern as Hive: local Docker builds (zero GHCR storage), `1010:1010` ownership, bind-mounted state under `/data/docker/ocad`, and Traefik + Authentik `sso` forward auth.

---

## Environment & Paths

- **Host:** `192.168.1.16`
- **Access:** SSH (`ssh <user>@192.168.1.16`)
- **Base Path:** `/data/docker`
- **Application Path:** `/data/docker/ocad`
- **Runner Labels:** `self-hosted`, `ocad`

---

## Architecture Overview

```
[ Pull Request ]
       │
       ├──▶ GitHub Actions Linux CI (`ubuntu-latest`)
       │      • CI / Rust & Engine (OCaml dune + pool tests, cargo clippy, cargo test)
       │      • CI / Web Frontend & Deploy Config (vite build, compose YAML, Ruby plugin syntax)
       │
       └──▶ PR Agent (`ubuntu-latest`, OpenCode Go via GitHub OIDC)
              • Publishes `PR Agent - Review` and `PR Agent - Gate` check runs
                     │
                     ▼
       [ GitHub Native Auto-merge (`main-ci-and-pr-agent-gate` ruleset) ]
              • Squash-merges as your user when CI + `PR Agent - Gate` pass (no PAT needed)
                     │
                     ▼ (push to `main` or manual `workflow_dispatch`)
       [ Deploy (`[self-hosted, ocad]` on 192.168.1.16) ]
              • Waits for CI checks on `push`
              • Builds `ocad-web:latest` locally with `GIT_HASH=<sha>`
              • Copies `docker-compose.prod.yml` to `/data/docker/ocad/docker-compose.yml`
              • Runs `docker compose up -d --remove-orphans`
```

### Public Repository Security Guardrails

Because `jpg0/ocad` is a **public** repository:

- **`lbv-ocad` (`[self-hosted, ocad]`) runs only `deploy.yml`**, triggered exclusively by `push` to `main` or manual `workflow_dispatch` with `github.actor == github.repository_owner`. Never attach a `pull_request` workflow to the self-hosted runner.
- **`pr-agent.yml` runs on `ubuntu-latest`** and strictly checks that the PR is same-repo (`head.repo.full_name == github.repository`) and opened by `jpg0` before performing OpenCode OIDC token exchange or publishing `PR Agent - Gate`, including on `issue_comment` commands.
- **Native GitHub Auto-merge:** replaces any PAT-based merge workflow. Enable auto-merge on a PR in the UI or via `gh pr merge --auto --squash`; because your user enabled it, GitHub triggers `deploy.yml` on merge to `main` and deletes the branch automatically.
- **Branch ruleset (`main-ci-and-pr-agent-gate`):** requires `CI / Rust & Engine`, `CI / Web Frontend & Deploy Config`, and `PR Agent - Gate` before merging (with repository admin bypass).
- **GitHub Actions setting:** under **Settings → Actions → General**, keep **Require approval for all outside collaborators** enabled for fork pull requests.

### Network Exposure

- **`ocad-web`** publishes **no host port**. It joins the external `traefik` Docker network and Traefik routes `https://ocad.services.trillica.com` (behind Authentik `sso`) to `http://ocad-web:3000`.
- **PancakeSlicer** uses the existing host `pancakeslicer` stack running at `http://192.168.1.16:6868` (`network_mode: host` for LAN printer discovery) with `ORCA_WEB_BASE_PATH=/slicer` and `ORCA_WEB_ALLOWED_HOSTS=pancake.services.trillica.com,ocad.services.trillica.com`.
- **Manyfold** runs as a separate stack (like Paperless in Hive) and is referenced via `MANYFOLD_URL` in `.env.prod`.

Add OCAD to `/data/docker/traefik3/config/conf.d/_gen/services.yaml`:

```yaml
  ocad:
    url: http://ocad-web:3000
    local_bypass: false
```

The `traefik` Docker network must exist before deploying (`docker network create traefik` on a fresh host).

---

## Step 1: Prepare Host Directories & `.env.prod`

On `192.168.1.16`:

```bash
mkdir -p \
  /data/docker/ocad/workspace \
  /data/docker/ocad/data/claude-home

chgrp -R docker-services /data/docker/ocad
chmod -R 2775 /data/docker/ocad
```

Copy `.env.example` to `/data/docker/ocad/.env.prod`, fill in your values, and lock permissions:

```bash
cp /path/to/ocad/.env.example /data/docker/ocad/.env.prod
chmod 600 /data/docker/ocad/.env.prod
```

| Variable | Notes |
| --- | --- |
| `ANTHROPIC_API_KEY` | Optional if using OAuth login instead (`docker compose exec ocad-web claude login`, persisted in `/data/docker/ocad/data/claude-home`). |
| `OCAD_AUTH_TOKEN` | Optional secondary bearer/cookie gate inside `ocad-web`. Usually left empty behind Authentik `sso`. |
| `OCAD_MAX_CONCURRENT_EXPORTS` | Max concurrent STL/STEP exports (default `2`). |
| `PANCAKE_TOKEN` | Optional bearer token sent by `ocad-web` and `ocad-mcp` to `ocad-pancakeslicer`. |
| `ORCA_WEB_BEARER_TOKEN` | Optional bearer token enforced by `ocad-pancakeslicer` itself (match `PANCAKE_TOKEN` if set; leave blank for internal-only zero-login iframe UX). |
| `MANYFOLD_URL` | Internal URL to the separate Manyfold instance (e.g. `http://manyfold:3214`). |
| `MANYFOLD_CLIENT_ID` | Doorkeeper OAuth2 client ID from Manyfold (`read`, `write`, `upload` scopes). |
| `MANYFOLD_CLIENT_SECRET` | Doorkeeper OAuth2 client secret. |
| `MANYFOLD_OCAD_MIME` | MIME type registered by `deploy/manyfold-plugin` (default `text/x-ocad`). |

Secret variables are loaded **only** via `env_file: .env.prod` (never duplicated in `environment:`), so empty interpolation in the deploy directory cannot override them.

To enable `.ocad` and `.ml` files in your separate Manyfold stack, mount `./deploy/manyfold-plugin:/plugins/ocad:ro` into Manyfold with `PLUGINS_PATH=/plugins` and `MULTIUSER=enabled`. See [deploy/manyfold-plugin/README.md](../deploy/manyfold-plugin/README.md).

---

## Step 2: Install the Self-Hosted GitHub Actions Runner

On `192.168.1.16`, configure a dedicated runner for `jpg0/ocad` under your non-root user (member of `docker` and `docker-services`):

```bash
mkdir -p ~/actions-runner-ocad && cd ~/actions-runner-ocad

curl -o actions-runner-linux-x64.tar.gz -L https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-linux-x64-2.338.2.tar.gz
tar xzf ./actions-runner-linux-x64.tar.gz

./config.sh \
  --url https://github.com/jpg0/ocad \
  --token <RUNNER_REGISTRATION_TOKEN> \
  --labels ocad \
  --name "$(hostname)-ocad" \
  --unattended

cat << 'EOF' > ~/.config/systemd/user/actions-runner-ocad.service
[Unit]
Description=GitHub Actions Runner (OCAD)
After=network.target

[Service]
ExecStart=/home/jpg/actions-runner-ocad/run.sh
WorkingDirectory=/home/jpg/actions-runner-ocad
KillMode=process
KillSignal=SIGTERM
TimeoutStopSec=5min
Restart=always
RestartSec=5s

[Install]
WantedBy=default.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now actions-runner-ocad.service
```

---

## Step 3: Repository Secrets & GitHub Settings

**Zero repository secrets are required:**

- `pr-agent.yml` authenticates to OpenCode Go using **GitHub OIDC token exchange** (`id-token: write`). Global region must still be enabled in OpenCode Console privacy settings.
- Merging uses **GitHub's native Auto-merge** instead of a PAT. On `jpg0/ocad`:
  - `allow_auto_merge: true` and `delete_branch_on_merge: true`
  - Branch ruleset **`main-ci-and-pr-agent-gate`** requiring `CI / Rust & Engine`, `CI / Web Frontend & Deploy Config`, and `PR Agent - Gate`
- When opening a PR, click **Enable auto-merge** (or run `gh pr merge --auto --squash`). GitHub merges it as your user once all three checks pass, which triggers `deploy.yml`.

---

## Step 4: First Deploy & Verification

1. Trigger **Actions → Deploy → Run workflow** on `main` (or merge a PR to `main`).
2. Confirm both containers are healthy:

   ```bash
   cd /data/docker/ocad
   docker compose ps
   docker exec ocad-web curl -fsS http://127.0.0.1:3000/api/health
   ```

3. Open `https://ocad.services.trillica.com`, confirm Authentik redirects and loads the studio, verify the **Slice** tab loads `/slicer/`, and optionally sign in Claude once if not using `ANTHROPIC_API_KEY`:

   ```bash
   docker compose exec ocad-web claude login
   ```
