# Run it on a server

How to put Elmu on a real address, update it, back it up and bring it back. Commands run in Elmu's folder,
`~/elmu` with the installer.

## A public address

Elmu itself speaks plain HTTP. Put a reverse proxy with https in front, and tell Elmu its address in `.env`:

```bash
ELMU_PUBLIC_URL=https://elmu.example.com
ELMU_TRUST_PROXY=1
```

Then apply it:

```bash
docker compose up -d
```

`ELMU_PUBLIC_URL` is used in invite links, company sign-in, the chat widget and AI apps, so set it before
you use those. `ELMU_TRUST_PROXY=1` makes login and widget limits count each person's own address.

> [!WARNING]
> Set `ELMU_TRUST_PROXY=1` only when the proxy adds `X-Forwarded-For`, as both examples below do. Without
> a proxy, anyone could write their own address there.

With [Caddy](https://caddyserver.com), which gets the certificate by itself:

```
elmu.example.com {
    reverse_proxy 127.0.0.1:3568
}
```

With nginx:

```nginx
server {
    listen 443 ssl;
    server_name elmu.example.com;
    # ssl_certificate and ssl_certificate_key go here.

    client_max_body_size 25m;      # attached files are up to 20 MB
    location / {
        proxy_pass http://127.0.0.1:3568;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_read_timeout 300s;   # long answers
    }
}
```

If the proxy runs on another machine, set `ELMU_BIND` to an address it can reach, and let the firewall
allow only the proxy.

## Update

Run the install command again. It downloads the latest release, keeps `.env` and your data, and restarts
Elmu. Make a [backup](#back-up) first: an update may change the database, and an older version may not run
on it afterwards.

```bash
curl -fsSL https://raw.githubusercontent.com/indev-id/elmu/main/install.sh | sh
```

Elmu waits up to a minute for answers still being written. An answer that is cut off keeps what it had
found, and is marked as interrupted.

## Back up

Everything is in three Docker volumes: `elmu_db` (people, chats, settings), `elmu_data` (copies of data
files, and the key that unlocks stored passwords) and `elmu_secrets`. Save them **together**: without the
key, the stored passwords and API keys cannot be read.

```bash
docker compose stop
docker run --rm -v elmu_db:/v/db -v elmu_data:/v/data -v elmu_secrets:/v/secrets -v "$PWD/..":/out alpine \
  tar czf /out/elmu-backup.tgz -C /v .
docker compose start
```

This writes `elmu-backup.tgz` beside Elmu's folder.

> [!IMPORTANT]
> The backup holds the key and the passwords it unlocks. Store it as you would store those. If you set
> `ELMU_SECRET_KEY` in `.env`, back up `.env` too.

## Bring it back

On a new machine, install Elmu first. Then, in its folder, replace its data with the backup. This deletes
what that copy holds now:

```bash
docker compose down
docker run --rm -v elmu_db:/v/db -v elmu_data:/v/data -v elmu_secrets:/v/secrets -v "$PWD/..":/in:ro alpine \
  sh -c 'find /v/db /v/data /v/secrets -mindepth 1 -delete && tar xzf /in/elmu-backup.tgz -C /v'
docker compose up -d
```

Use the same version of Elmu, or a newer one. Try this once before you need it.

## Someone cannot sign in

An admin can make a reset link on the **People and access** page. When no admin can sign in, make one on
the server. It works once, within a day:

```bash
docker compose exec elmu elmu reset-link you@example.com
```

## When something is wrong

| What you see | What to do |
| --- | --- |
| The page does not open | `docker compose ps`, then `docker compose logs elmu` |
| A database on the same machine is not found | Use `host.docker.internal` as the host, not `localhost` |
| Claude or ChatGPT cannot connect | They need a public https address in `ELMU_PUBLIC_URL`. See [AI apps](ai-apps.md) |
| Company sign-in returns to the wrong address | Set `ELMU_PUBLIC_URL`, then register the address Elmu shows |
| Website visitors are told to wait after few questions | Behind a proxy, set `ELMU_TRUST_PROXY=1` |

## Commands

Run each as `docker compose exec elmu elmu <command>`:

| Command | What it does |
| --- | --- |
| `reset-link <email>` | Makes a link for choosing a new password |
| `health` | Checks that Elmu answers. Docker runs it every 10 seconds |
| `version` | Shows the version |

`serve` and `init` are what the containers run by themselves.
