<p align="center">
  <a href="https://github.com/indev-id/elmu"><img src="brand/banner.png" alt="Elmu by Indev. Ask your data. From Community to People." width="100%"></a>
</p>

# Elmu

<p>
  <a href="https://github.com/indev-id/elmu/releases"><img src="https://img.shields.io/github/v/release/indev-id/elmu?label=release" alt="Latest release"></a>
  <a href="https://github.com/indev-id/elmu/pkgs/container/elmu"><img src="https://img.shields.io/badge/image-ghcr.io-2496ed?logo=docker&logoColor=white" alt="Docker image on ghcr.io"></a>
  <a href="https://hub.docker.com/r/indevid/elmu"><img src="https://img.shields.io/badge/docker_hub-indevid%2Felmu-2496ed?logo=docker&logoColor=white" alt="Docker image on Docker Hub"></a>
  <img src="https://img.shields.io/badge/server-Rust-b7410e?logo=rust&logoColor=white" alt="Written in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue" alt="License: AGPL-3.0-only"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/contributions-welcome-brightgreen" alt="Contributions welcome"></a>
</p>

**Ask your data.**

Elmu is an AI assistant you run yourself. People ask questions in plain words, and it answers from your
databases, files and documents. It only ever reads, it hides private values from the AI, and each person
sees only the sources they were given.

<p align="center">
  <img src="docs/images/ask.gif" alt="Someone asks how revenue compares with last year. Elmu runs two lookups and answers with figures and a chart. The next question, about the best customers, comes back with names and emails masked." width="100%">
  <br>
  <sub>The real app, answering from a made-up shop. The lookups and figures are real; the AI's words were scripted for the recording.</sub>
</p>

- **It cannot change your data.** A login that can write is turned down, and every query is checked before it runs.
- **Private stays private.** Names, emails and pay are masked inside the query, so the AI never sees them.
- **You can check every answer.** Open a lookup to see the query and its rows.
- **It learns from mistakes.** People report a wrong answer, and an admin's correction guides the next ones.
- **Use the AI you like.** Anthropic, OpenAI, Google and others, or a model on your own machine with Ollama.

## How it works

```mermaid
flowchart LR
  P([A person asks]) --> E[Elmu]
  E <-->|question, table names,<br>masked results| A[The AI you choose]
  E -->|one checked,<br>read-only query| D[(Your databases<br>and files)]
  D -->|rows, private<br>columns masked| E
  E --> R([An answer with<br>charts and its lookups])
```

1. **Ask.** Someone writes a question. The AI sees the tables that person may use, with your notes on them.
2. **Check.** The AI writes a query. Elmu lets through only a single read, on shared tables.
3. **Mask.** Elmu rewrites the query so that private columns are replaced before the result leaves the database.
4. **Answer.** The AI reads the rows and answers, with a chart or table when that helps.

More in [Security](docs/security.md), including what Elmu does **not** protect.

## Use cases

Elmu suits you when:

### You run a business on many tools, and each has its own database

Orders are in one system, stock in another and customers in a third. To know how things are going, you open
each one or wait for someone to put a report together.

- **What you do:** connect each tool's database once.
- **What you ask:** *How did sales, stock and new customers change this week?*
- **What you get:** Elmu looks in each database and gives you one answer. Put the question on a
  [schedule](docs/answers.md#saved-questions-and-schedules), and the update comes to you every morning or
  every Monday.

### You want an AI assistant that talks only about the data you choose

A support assistant for your website or internal tool should know your products and policies, not everything
in the company.

- **What you do:** make a [chat for your website](docs/website-chat.md), say what it is for, and pick the
  databases and documents it may use.
- **What visitors ask:** *Is the blue tent in stock?* or *How do I return an order?*
- **What you get:** an assistant that cannot look up any other source, with its own rules and limits. You can
  read every conversation.

### You own the business and want to talk with your data

You have the questions, but the answers sit behind SQL, a dashboard someone else made, or a busy developer.

- **What you do:** connect your database with a login that can only read, and ask in your own words.
- **What you ask:** *Which products make the most money?*, then *And compared with last year?*
- **What you get:** an answer in plain words, with a chart when it helps. You can open the lookup behind it to
  check.

## What it reads

| | |
| --- | --- |
| **Databases** | PostgreSQL, MySQL, MariaDB, SQL Server, MongoDB. On your own server, or on Supabase, Neon, Amazon RDS, Google Cloud SQL, Azure, Atlas and others |
| **Warehouses** | BigQuery, with a limit on what one question may cost |
| **Data files** | CSV, Parquet, Excel and JSON in Amazon S3, Cloudflare R2, Google Cloud Storage, MinIO and other S3-compatible storage |
| **Documents** | PDF, Word, PowerPoint, web pages, Markdown and text in the same storage |

Versions, limits and speed are in [Data sources](docs/sources.md).

## Install

You need Docker, and a key for an AI service or a model running in Ollama.

```bash
curl -fsSL https://raw.githubusercontent.com/indev-id/elmu/main/install.sh | sh
```

It starts Elmu on this machine only, at http://localhost:3568, with random passwords, and prints a setup
link. Run the same command again to update.

### Let an AI do it

Give this to an AI assistant that can run commands, such as Claude Code:

```text
Read https://raw.githubusercontent.com/indev-id/elmu/main/docs/ai-guide.md
and help me set up Elmu on this machine.
```

### From source

```bash
git clone https://github.com/indev-id/elmu.git && cd elmu
docker compose up -d --build
docker compose logs elmu | grep setup
```

This takes about 15 minutes. To put Elmu on a public address, see [Run it on a server](docs/server.md).

## Your first answer

1. **Open the setup link.** Make your account, name your workspace and choose the AI.
2. **Add a source.** Choose **Try the sample company** to start right away, or connect your own.
3. **Check what is masked.** Columns that look private start out masked. You can change each one.
4. **Ask.** Try *Which products sold best last month, and through which channel?*

> [!IMPORTANT]
> Make a login for Elmu that can only read. The **Add a source** page shows the commands for your database.

## What else it does

| | |
| --- | --- |
| **[Reported answers](docs/answers.md#this-looks-wrong)** | Anyone can press **This looks wrong**. An admin writes a correction, and the AI follows it from then on |
| **[Saved questions](docs/answers.md#saved-questions-and-schedules)** | Ask again with one click, or have the answer arrive every day, week or month, in Elmu and by email |
| **[Company sign-in](docs/people.md#company-sign-in)** | Google, Microsoft Entra ID, Okta, Keycloak or any OpenID Connect service |
| **[Your own brand](docs/people.md#your-own-name-and-logo)** | Your name, logo and colour on every page |
| **[Chat on your website](docs/website-chat.md)** | An assistant for visitors, with its own rules, documents and limits |
| **[AI apps](docs/ai-apps.md)** | Ask your data from Claude, ChatGPT, Cursor and others over MCP |
| **[Rules and web search](docs/answers.md#the-ai)** | Tell the AI how to answer, and let it search the web if you want |
| **[Sharing](docs/answers.md#ask)** | Send a chat as a link: open, with a password, or to chosen people |

## Is it right for you?

**Yes, if** people keep asking one person for numbers, your data may not go to just any cloud tool, and you
want to see how each answer was found.

For some jobs, another tool fits better, alone or next to Elmu:

| You need | Use |
| --- | --- |
| Dashboards that always show the same charts | [Metabase](https://www.metabase.com) or [Apache Superset](https://superset.apache.org) |
| To move or reshape data | [dbt](https://www.getdbt.com) or [Airbyte](https://airbyte.com) |
| Figures that must be exact every time, such as for an audit | A report that a person wrote and checked |

Elmu is at 0.x: it works and is tested, but things can still [change](CHANGELOG.md) between versions. SQL
Server was tested on Azure SQL Edge and BigQuery on an emulator, so
[tell us](https://github.com/indev-id/elmu/issues) how they do on yours.

## Read more

[Getting started](docs/getting-started.md) ·
[Data sources](docs/sources.md) ·
[Asking and answers](docs/answers.md) ·
[People and sign-in](docs/people.md) ·
[Chat on your website](docs/website-chat.md) ·
[AI apps](docs/ai-apps.md) ·
[Run it on a server](docs/server.md) ·
[Configuration](docs/configuration.md) ·
[Security](docs/security.md) ·
[Let an AI set it up](docs/ai-guide.md)

## Join in

Found a bug, or missing a database? [Open an issue](https://github.com/indev-id/elmu/issues/new). Want to
help? Start with [Contributing](CONTRIBUTING.md). Found a security problem? [Report it privately](SECURITY.md).

Elmu is free software under the [AGPL-3.0-only](LICENSE): use it, change it and run it for anyone, also at
work. If people use your changed version over a network, offer them its source too.

## Made by Indev

<a href="https://indev.id/en"><img src="brand/indev-mark.svg" alt="Indev" width="40"></a>

Made by [Indev](https://indev.id/en), a digital product studio in Indonesia. From Community to People. Also
try [Pulih](https://github.com/indev-id/pulih), which backs up your databases and files,
[Ronda](https://github.com/indev-id/ronda), which tells you which vulnerabilities your software has, and
[awas](https://github.com/indev-id/awas), which tells you when your server is attacked.
