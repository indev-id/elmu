# Getting started

From nothing to a first answer. You need Docker, and a key for an AI service or a model running in
[Ollama](https://ollama.com).

## 1. Install

```bash
curl -fsSL https://raw.githubusercontent.com/indev-id/elmu/main/install.sh | sh
```

The script checks Docker, puts Elmu's files in `~/elmu`, starts it with its own database and random
passwords, and prints a setup link. Elmu listens only on this machine, at http://localhost:3568.

Settings go before `sh`, for example `| ELMU_PORT=8080 sh`:

| Setting | What it does | Default |
| --- | --- | --- |
| `ELMU_DIR` | Where Elmu's files go. Its data stays in Docker volumes | `~/elmu` |
| `ELMU_VERSION` | A release, such as `v0.1.0` | the latest |
| `ELMU_PORT` | The port on this machine | `3568` |
| `ELMU_DEMO=1` | Also starts the [demo shop](#try-it-with-the-demo-shop) | off |

> [!NOTE]
> Keep only `.env` in Elmu's folder. An update replaces every other file there.

### From source

```bash
git clone https://github.com/indev-id/elmu.git && cd elmu
docker compose up -d --build
docker compose logs elmu | grep setup
```

The build takes about 15 minutes, because it compiles DuckDB, the engine for data files. Each build job
needs about 1 GB of memory. With less than 8 GB for Docker, use fewer jobs first:
`docker compose build --build-arg JOBS=2`.

## 2. Set it up

Open the setup link. It holds a one-time code, so only someone who can run Docker here can create the
first admin. Lost it? `docker compose logs elmu | grep setup` in `~/elmu` shows it again.

1. **Your account.** Name, email and a password of at least 12 characters.
2. **Your workspace.** Its name, and a sentence about what you do. The AI reads that sentence.
3. **The AI.** Choose a provider, paste a key and pick a model. For Ollama on the same machine, use
   `http://host.docker.internal:11434`.
4. **A first source.** Connect your own ([how](sources.md)), or choose **Try the sample company**: a
   made-up coffee company with products, customers, staff and a year of orders.

## 3. Ask

Try *Which products sold best last month, and through which channel?* Open a lookup above the answer to
see the query and the rows it came from.

In the sample company, names, contact details and pay come back masked, as they would for real data.

## 4. Before others use it

1. Write a note on tables whose names don't explain themselves, and check which columns are masked:
   [Data sources](sources.md#choose-what-is-shared).
2. Put Elmu on an https address: [Run it on a server](server.md).
3. Invite people and choose what each may ask about: [People and sign-in](people.md).
4. Set up [backups](server.md#back-up).

## Try it with the demo shop

Trailhead Outfitters is a made-up outdoor shop, to try real connections. Start it from Elmu's folder:

```bash
docker compose --profile demo up -d
```

It has three parts, each with a login that can only read. The password is `try-elmu-demo` for all three.

| Choose | Host | Port | Database or bucket | User or access key |
| --- | --- | --- | --- | --- |
| PostgreSQL: orders, products, stores | `demo-db` | `5432` | `shop` | `elmu_reader` |
| MongoDB: reviews, loyalty members, web sessions | `demo-mongo` | `27017` | `trailhead` | `elmu_reader` |
| MinIO: exports, policies and reports | `demo-files` | `9000`, plain HTTP | `trailhead-exports` | `elmu-reader` |

Stop it again with `docker compose --profile demo stop demo-db demo-mongo demo-files`.
