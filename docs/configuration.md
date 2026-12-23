# Configuration

Almost everything is set in Elmu itself, under **Settings**. The file `.env` in Elmu's folder holds only
what must be known before it starts. Every line is optional. After a change, run `docker compose up -d`.

## In `.env`

| Setting | What it does | Default |
| --- | --- | --- |
| `ELMU_PUBLIC_URL` | The address people open Elmu at | `http://localhost:3568` |
| `ELMU_TRUST_PROXY` | `1` behind a [reverse proxy](server.md#a-public-address) that sets `X-Forwarded-For` | off |
| `ELMU_BIND` | The address Elmu listens on. `0.0.0.0` opens it to the network | `127.0.0.1` |
| `ELMU_PORT` | The port on this machine | `3568` |
| `ELMU_SECRET_KEY` | The key that encrypts stored passwords and API keys: 32 bytes in base64, from `openssl rand -base64 32` | made on first start, in the `data` volume |
| `ELMU_IMAGE` | The image to run. The installer sets it. Releases after 0.1.0 are also on Docker Hub, as `indevid/elmu` | `ghcr.io/indev-id/elmu:latest` |

> [!WARNING]
> Choose `ELMU_SECRET_KEY` before the first start. If it changes later, Elmu can no longer read the
> passwords and keys it has stored.

These set where the limits start. An admin can change each one under **Settings → Data and storage**, and
**Use the defaults** goes back to these:

| Setting | What it limits | Default |
| --- | --- | --- |
| `ELMU_KEEP_ACTIVITY_DAYS` | Days the activity log, website chats and handled reports are kept | `180` |
| `ELMU_KEEP_USAGE_DAYS` | Days usage records are kept | `400` |
| `ELMU_FILES_MAX_GB` | Data one file source may keep | `20` |
| `ELMU_FILES_QUERY_SECONDS` | Time for a question on files | `120` |
| `ELMU_FILES_MEMORY` | Memory for questions on one file source, such as `4GB` | `2GB` |
| `ELMU_BIGQUERY_MAX_GB` | Data one BigQuery question may read | `50` |

The settings of the demo shop are in [.env.example](../.env.example).

## In Elmu

| Page | What is there |
| --- | --- |
| **Settings → Workspace** | Name, and what you do. The AI reads both |
| **Settings → Branding** | Your own [name, logo and colour](people.md#your-own-name-and-logo) |
| **Settings → Sign-in** | [Company sign-in](people.md#company-sign-in), and who may use a password |
| **Settings → Email** | The mail server for [scheduled answers](answers.md#email) |
| **Settings → Data and storage** | How long records are kept, and the limits above |
| **Settings → Server** | The address and version |
| **AI engine** | [Models, rules and web search](answers.md#the-ai) |
| **Data sources** | [What Elmu reads](sources.md) and what is masked |
| **People and access** | [Who can ask about what](people.md) |
| **Developers** | [AI apps](ai-apps.md) and [chat on your website](website-chat.md) |

## What Elmu removes by itself

Every hour: records older than the limits above, ended sign-ins, links and app keys that ran out, attached
files nobody sent, and invites that ran out more than 90 days ago.
