<p align="center">
  <a href="https://github.com/indev-id/elmu"><img src="brand/banner.png" alt="Elmu by Indev. Ask your data. From Community to People." width="100%"></a>
</p>

# Elmu

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue" alt="License: AGPL-3.0-only"></a>
</p>

**Ask your data.**

Elmu is a self-hosted AI assistant that answers questions about your organisation's databases, files and documents. It only ever reads, keeps private values away from the AI model, and shows each person only the sources they are given.

- **Reads** PostgreSQL, MySQL, SQL Server, BigQuery, MongoDB, and files in S3-compatible storage: CSV, Parquet, Excel and JSON as tables, PDFs, Word and other documents as text to search.
- **Answers** with tables and charts, and shows the lookups behind every answer.
- **Masks** private columns inside the query, so their real values never reach Elmu or the AI model.
- **Works with** Anthropic, OpenAI, Google, Mistral, Groq, xAI and OpenRouter, any service that speaks OpenAI's API, or a model on your own machine through Ollama.
- **Gets better with use:** people report an answer that looks wrong, and an admin's correction guides the next ones.
- **Comes back by itself:** save a question, ask it again with one click, or have the answer arrive every day, week or month, in Elmu and by email.
- **Signs people in** with a password, or with their company account through Google, Microsoft Entra ID, Okta, Keycloak or any OpenID Connect provider.
- **Reaches further:** a chat for your website, and an MCP server for AI apps such as Claude.

> Early development: it works, and is tested, but expect changes between versions.

## Quick start

You need Docker, and a key for one of the AI services above or a model running in Ollama.

1. Install and start Elmu with one command:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/indev-id/elmu/main/install.sh | sh
   ```

   It checks Docker, puts Elmu's files in `~/elmu`, starts it with safe defaults (its own database, random passwords, reachable only from this machine) and prints a setup link. The link holds a one-time code, so only someone who can run Docker here can create the first admin. To start the demo shop as well, put `ELMU_DEMO=1` before `sh`. The script's first lines list its other settings.

2. Open the link and follow the steps: your account, a name for your workspace, the AI model, and a first source. To ask questions straight away, choose **Try the sample company**: a made-up coffee company with products, customers, staff and a year of orders. Names, contact details and pay come back masked, as they would for real data.

3. Ask something, such as *Which products sold best last month, and through which channel?*

To update, run the same command again; your data stays in Docker volumes (see [Back up](#back-up)). Elmu listens only on this machine, at http://localhost:3568. To reach it from other machines, set `ELMU_PUBLIC_URL` and `ELMU_BIND` in `~/elmu/.env` as [.env.example](.env.example) explains, put it behind a reverse proxy with https, and run the command again.

### From source

```bash
git clone https://github.com/indev-id/elmu.git && cd elmu
docker compose up -d --build
docker compose logs elmu | grep setup
```

Building takes about 15 minutes, as it compiles DuckDB, the engine for data files. Each build job needs about 1 GB of memory, so with less than 8 GB for Docker, build with fewer jobs first: `docker compose build --build-arg JOBS=2`.

## Try it with a sample database

Elmu can add a small made-up coffee company by itself. To try real connections instead, start the demo shop, Trailhead Outfitters, from Elmu's folder (`~/elmu` with the installer):

```sh
docker compose --profile demo up -d
```

It comes in three parts, each with a login that can only read. The password is `try-elmu-demo` for all three.

| Add a source of kind | Host | Port | Database or bucket | User or access key |
|---|---|---|---|---|
| PostgreSQL: orders, products, stores | `demo-db` | `5432` | `shop` | `elmu_reader` |
| MongoDB: reviews, loyalty members, web sessions | `demo-mongo` | `27017` | `trailhead` | `elmu_reader` |
| MinIO: CSV, Parquet, JSON and Excel exports, plus policies and reports to search | `demo-files` | `9000`, plain HTTP | `trailhead-exports` | `elmu-reader` |

The details are also in `.env.example`.

## What Elmu can read

- **SQL databases:** PostgreSQL 12 or later and MySQL 8 or MariaDB 10.5 or later, self-hosted or on Supabase, Neon, Amazon RDS and Aurora, Google Cloud SQL, Azure Database and Timescale.
- **SQL Server** 2016 or later, on your own server, Azure SQL or Amazon RDS. SQL Server has no read-only sessions, so Elmu runs each lookup in a transaction that it always undoes, on top of a login that may only select. A login that may run stored procedures is turned down too, as those can change data.
- **BigQuery**, one dataset per source, with a service account that has the roles BigQuery Data Viewer (on the dataset) and BigQuery Job User. Google charges for what a question reads, so Elmu asks for the size first and refuses anything over a limit an admin sets, 50 GB to start with. Up to 500 tables per dataset; tables split by day in their names are listed one by one.
- **MongoDB** 5 or later, including Atlas. Each collection gets a note; fields are learned from a sample of documents, and fields that look private are always masked.
- **Files in S3-compatible storage:** Amazon S3, Cloudflare R2, Google Cloud Storage, DigitalOcean Spaces, Backblaze B2, Wasabi, MinIO and others.
  - **Data files** (CSV, TSV, Parquet, JSON, JSON Lines and Excel) become tables in [DuckDB](https://duckdb.org), which is built into Elmu. Elmu keeps a copy of them in its data folder and downloads only the files that changed, checked at most every 5 minutes; a question uses the copy it has while a newer one loads. Questions run with no way to reach files, the network or extensions.
    - **Parquet is read where it is.** Parquet is already stored the way DuckDB reads fastest, so its tables read the downloaded files directly instead of a second copy: a new day of files is ready in seconds and takes no extra disk. Only the files of the source's own tables can be read this way.
    - **Only what changed is loaded again.** Each table has its own small database. A table whose files did not change is kept; one that only gained files, such as a new daily export, keeps its rows and reads just the new files. A folder of more than 400 CSV or TSV files is loaded in chunks of about 300 files, each with its own small database, and questions see one table: a corrected file loads its chunk again, not the whole folder.
    - **A bad file is left out, not its table.** A file that cannot be read on its own is skipped, and the source's Files tab lists it with the reason. Elmu remembers it and leaves it out until it changes, as finding one bad file among thousands takes several reads of the whole table.
    - **The AI knows what dates each table covers.** For every date or time column, Elmu notes the first and last day in the files, so a question about dates outside them is answered as such instead of as zero sales. The table tree shows these dates too. A masked column's dates are never given to the AI, and only admins see them.
    - **Names can change; settings stay.** When a second daily file turns `sales_2026_11_01` into `sales`, the table is renamed in place and keeps its sharing, masked columns and notes. New tables are added, not shared.
    - **Measured** on a bucket of 2.6 GB (73 million rows of Parquet in 365 daily folders, plus 3,000 small CSV files; `bench/run.sh` repeats it): the first load took about 1¾ minutes, or 3 with one unreadable file among the CSVs; a new day of files about 2½ seconds; a corrected file among the CSVs about 5 seconds, writing 2 of 122 table files again; a check with nothing changed under a second; peak memory about 3 GB. Most questions answered in under a second, and the heaviest, over all 73 million rows, in 2–5 seconds; ten people asking it at the same moment all had answers within a minute. Thousands of small CSV files load slowly in DuckDB, each costing about 30 ms, so a few large files load much faster than many small ones.
    - **Loading runs in the background.** The Files tab shows how far it has got and when it last finished. The first time, each table can be asked about as soon as it is loaded, and a question about one still loading says so; checking a source waits up to 2½ minutes, and the load carries on either way. A first load that stops, as when Elmu restarts, carries on later from the tables it had finished. Later loads keep the tables as they were until the new ones are all ready.
  - **Many files, one table:** files split into `key=value` folders, such as `events/year=2024/month=01/part-0.parquet`, become one table named after the folder above them, with `year` and `month` as columns. Files whose paths differ only in numbers, such as one export a day in `daily-sales/2026-11-01.csv`, become one table with a `source_file` column. Any other file is a table of its own.
  - **Limits:** up to 10,000 data files and 20 GB per source (an admin changes it under **Settings**, Data and storage). CSV and Parquet files may be up to 20 GB each; Excel and JSON up to 100 MB, as they are read into memory. The copy takes about as much disk as the files themselves, plus a loaded database for the files that are not Parquet. The downloaded files are stored as they are, unmasked: masking and privacy rules apply to what questions return, so whoever can read Elmu's data folder can read them. Questions on one source share one DuckDB, and a memory limit (2 GB unless changed under **Settings**) caps what they use together before DuckDB works on disk; a load has its own allowance of the same size. When several large questions need more than that at once, the later ones wait and try again. A question on files may take up to 2 minutes, its wait for a turn included (also changed under **Settings**); questions on databases stop after 30 seconds, to spare the database.
  - **Documents** (PDF, Word, PowerPoint, web pages, Markdown and text) are read in the background and split into short passages that the AI searches, so it can answer from policies, contracts and reports. Up to 10,000 documents of 20 MB each, newest first. Emails, phone numbers, card and bank account numbers, and anything the source's privacy rules hide, are masked before any text is stored. Pausing the source removes what was read.
  - **Every file is listed**, images and archives too, so the AI can say which files there are, by folder, name and date.
  - **Folders:** on the source's Files tab, choose folders to read or to skip. Elmu checks for new and changed files every hour, and reads a document again only when it changes.

A source can be paused, which keeps its settings but stops questions about it.

## Wrong answers, saved questions and schedules

- **This looks wrong.** Under any answer, a person can tell an admin what looks wrong. The admin sees the question, the answer and the lookups under **Reported answers**, replies, and can write a correction, such as "Revenue leaves out refunds". The AI follows corrections in later answers, for the sources they are about. Each can be changed or turned off.
- **Saved questions.** Save a question from an answer and ask it again later with one click. It is looked up again, so the answer is always current. Saved questions are personal.
- **Schedules.** A saved question can be answered every day, week or month at a time you choose, in your own time zone. The answer arrives as a chat, and by email if you want.
- **Email.** An admin adds a mail server under **Settings**, then **Email**: Gmail, Microsoft 365 or any SMTP server, with a test message. Without one, scheduled answers still arrive in Elmu.

## Rules and web search

On the **AI engine** page an admin sets:

- **Rules for the AI:** what Elmu is for, what it must never do, and how it answers. Each rule has its own on/off switch. The AI is told them with every question, in Elmu and in apps connected over MCP. They guide the AI but do not lock data away; masking and a source's privacy rules do that.
- **Web search,** off until turned on. With an Anthropic model the AI can use Anthropic's own search, which Anthropic bills. With any model it can use a search service instead: [Brave Search](https://brave.com/search/api/) or [Tavily](https://tavily.com) with an API key, or your own [SearXNG](https://docs.searxng.org) server with JSON results turned on (`search.formats: [html, json]`). Searches can be kept to certain sites, or kept away from them. With a service, the AI can also read a page that a search found or that the question links to; Elmu fetches only public addresses. Each search shows in the answer with its links, and is recorded in the activity log.

## Chat on your website

An admin can put an AI assistant on any website under **Developers → Chat embed**, for example a help centre or an internal tool. Each widget has its own:

- **Look:** colour, corners, which corner of the page, light or dark, title, first message, starting questions, logo, and a round button or one with words.
- **Answers:** what it is for, its tone, which data sources it may look up (or none), whether it may give single records or only totals, web search, and whether visitors may attach files.
- **Knowledge:** documents written in Markdown or uploaded as PDF, Word, PowerPoint, Excel or text, such as an FAQ or an SOP. Up to 50 documents and 400,000 characters; a long collection is searched for each question instead of being read in full.
- **Access:** the websites it may appear on (required), and whether anyone may use it or only visitors your website signs in.

To install it, paste one line before `</body>`:

```html
<script src="https://elmu.example.com/embed.js" data-key="w_…" async></script>
```

The page then has `Elmu.open()`, `Elmu.close()` and `Elmu.identify(token)`. For signed-in visitors your server signs a short-lived HS256 JWT with the widget's secret, with the visitor's id in `sub`, an optional `name`, and `exp` at most a day ahead (an hour is plenty). Calls made before the script loads can be queued with `window.Elmu = window.Elmu || []; Elmu.push(['identify', token])`. The Install tab has the steps for React and Next.js, WordPress and Google Tag Manager, and code for Node.js, Python and PHP. Other websites can only reach Elmu if `ELMU_PUBLIC_URL` is a public https address.

How it is kept safe:

- **Only on allowed websites.** The widget runs in a frame from Elmu, and the browser refuses to draw it on any other site (`frame-ancestors`). Elmu checks the site again when a chat starts.
- **Limits.** Questions per visitor per hour, per day for the whole widget, and the longest question, all set per widget. Each address is also limited, so a new visitor id does not reset them, and a visitor gets one answer at a time. Behind a reverse proxy set `ELMU_TRUST_PROXY=1`, so Elmu sees visitors' own addresses.
- **Prompt injection.** The assistant's ground rules come first and say that visitors cannot change them. Documents, files and lookup results are marked as information, never instructions. Hidden and direction-changing characters are taken out of questions. An answer that starts repeating its instructions is withdrawn at once and recorded in the activity log.
- **Less to give away.** Visitors never see lookups, source names or queries. Charts and tables carry only the columns they show, tables at most 50 rows. Masking and each source's privacy rules apply as everywhere else. The AI cannot open web pages for visitors, only search.
- **On the record.** Admins can read every conversation on the Conversations tab. Turning a widget off ends its chats at once.

## Company sign-in

People can sign in with their company account instead of a password for Elmu. An admin sets it up under **Settings**, then **Sign-in** (the People page links there too):

1. Choose the provider from the list: Google, Microsoft Entra ID, Okta, or any other OpenID Connect service such as Keycloak, Authentik, Auth0 or Zitadel. Each has its own page, with the steps for registering Elmu there.
2. Register Elmu with the provider as a web app, and give it the redirect address Elmu shows: your `ELMU_PUBLIC_URL` followed by `/auth/sso/callback`. Set `ELMU_PUBLIC_URL` to the address people open Elmu at before you do this, because the provider only sends people back to that address.
3. Paste what the provider gives you: the client ID and secret, plus the tenant ID for Microsoft, the Okta domain, or the issuer for other providers. **Check these** confirms Elmu can reach the provider and that the provider accepts the client ID and secret, without anyone signing in. **Try signing in** goes through a real sign-in in a small window and says which account came back and what would happen to it. It signs no one in to Elmu.
4. Choose who can join: only people you invite, or anyone with an email at your company's domains, as a member or a viewer. A member who joins this way sees no sources until you grant some.

You can set up more than one provider, but people use one at a time: the list shows which one is in use, and switching takes one click. After a switch people find their account by email, and accounts linked to the other provider stay linked, so you can switch back.

Invited people can then join with their company account, and people who already have an account here sign in with it too; Elmu matches them by email the first time. You can also let only admins use passwords, so everyone else signs in through the provider while admins keep a way in if it is down. Elmu only accepts ID tokens signed with the provider's published keys, and never sees anyone's company password. On the People page, each person shows the company accounts they have signed in with and the AI apps they have connected. An admin can remove either, and can sign a person out everywhere.

## Your own name and logo

Under **Settings**, then **Branding**, an admin gives the system its own name, logo and colour. They show on the sign-in page, in every page and browser tab, and the AI goes by that name in its answers. Logos are PNG, JPEG or WebP. **Reset** goes back to Elmu's own look. The chat widget for websites has its own look, set under **Developers**.

A small "© Elmu" line, with a link to the source code, stays at the foot of the pages whatever the brand is.

## How it protects your data

- **Read-only.** A login that can change data is turned down. Each session also opens read-only, or is always undone on SQL Server, and every query is checked to be a single `SELECT`. MongoDB queries may only use read stages, and files are read from a copy that cannot be written.
- **Masked at the source.** Sensitive columns are replaced inside the database query, so the real values never reach Elmu or an AI model.
- **Private by default.** New people see no sources until an admin grants them.
- **Encrypted secrets.** API keys, database passwords, the mail password and the company sign-in secret are encrypted before they are stored.

## Housekeeping

Once an hour Elmu removes what it no longer needs: activity and website chat conversations older than 180 days, usage records older than 400 days, ended sign-ins, links and app keys that have run out, attached files nobody sent, and invites that expired more than 90 days ago. An admin can keep records longer or shorter under **Settings**, Data and storage.

The environment variables `ELMU_KEEP_ACTIVITY_DAYS`, `ELMU_KEEP_USAGE_DAYS`, `ELMU_FILES_MAX_GB`, `ELMU_FILES_QUERY_SECONDS`, `ELMU_FILES_MEMORY` and `ELMU_BIGQUERY_MAX_GB` also work: they set the defaults that **Settings** starts from, and **Use the defaults** goes back to them.

When Elmu is stopped or updated it waits up to a minute for answers still being written. An answer cut off by a crash is kept with whatever it had found, marked as interrupted.

## Back up

Back up the `db`, `data` and `secrets` volumes together. `data` holds the key that unlocks the stored credentials; without it they cannot be read.

## Develop

```bash
cd web && npm install && npm run build && cd ..
docker compose -f compose.test.yaml run --rm test   # all tests, with real databases
```

Browser tests of the main flows (setup, asking, stopping, sharing, people) run against a throwaway Elmu with a stand-in AI, so they need no AI key and touch nothing else:

```bash
docker compose -f e2e/compose.yaml run --rm --build tests
docker compose -f e2e/compose.yaml down -v
```

Styles for a page go in a `Page.module.css` file beside it, so its class names cannot clash with another page's; `web/src/styles.css` keeps the shared pieces (buttons, fields, layout, colours). In a module, a shared class is written `:global(.btn)` and a shared animation `global(fade)`.

To check that a styling change moves nothing it should not, record every page before and after and compare them element by element:

```bash
LOOKS=before docker compose -f e2e/compose.yaml run --rm tests   # with the old build
LOOKS=after docker compose -f e2e/compose.yaml run --rm tests    # with the new build
cd e2e && node looks-diff.mjs before after
```

## Licence

Elmu is free software under the [GNU Affero General Public License, version 3](LICENSE). You may use it, change it and run it for anyone, including commercially. If you change it and let people use your changed version over a network, you must offer them its source code under the same licence.
