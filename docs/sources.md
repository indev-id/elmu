# Data sources

What Elmu can read, how to connect it, and how to choose what people and the AI see. Elmu only reads. It
checks every login before it saves anything, and turns down one that can change data.

![Elmu turns down a database login that can write, then connects with one that can only read](images/connect.gif)

## Connect one

Open **Data sources → Add a source** and choose what you have. The page shows where to find each detail in
your provider's console, and the commands that make a login that can only read.

- **On the same machine as Elmu:** use `host.docker.internal` as the host, not `localhost`.
- **In the cloud:** the database must accept connections from Elmu's address.

A source can be paused. That keeps its settings and stops questions about it.

## What Elmu reads

| | Versions and services |
| --- | --- |
| **PostgreSQL** | 12 or later. Also Supabase, Neon, Amazon RDS and Aurora, Google Cloud SQL, Azure Database, Timescale |
| **MySQL, MariaDB** | MySQL 8, MariaDB 10.5 or later. Also Amazon RDS and Aurora, Google Cloud SQL, Azure Database |
| **SQL Server** | 2016 or later. Also Azure SQL and Amazon RDS |
| **BigQuery** | One dataset for each source |
| **MongoDB** | 5 or later. Also Atlas |
| **Files** | Amazon S3, Cloudflare R2, Google Cloud Storage, DigitalOcean Spaces, Backblaze B2, Wasabi, MinIO and other S3-compatible storage |

A question on a database stops after 30 seconds, to spare the database, and brings back at most 5,000 rows.

### SQL Server

SQL Server has no read-only sessions, so Elmu runs each lookup in a transaction that it always undoes, on
top of a login that may only select. A login that may run stored procedures is turned down too, because
those can change data.

### BigQuery

Elmu uses a service account with two roles: **BigQuery Data Viewer** on the dataset and **BigQuery Job
User** on the project. Google charges for what a question reads. Elmu asks for the size first, and refuses
anything over a limit: 50 GB, unless you change it under **Settings → Data and storage**. A dataset can have
up to 500 tables, and tables split by day in their names are listed one by one.

### MongoDB

Elmu learns the fields of each collection from a sample of documents. Fields that look private are always
masked.

## Choose what is shared

Each source has a page with these tabs:

- **Tables and notes.** Tick the tables people may ask about, mask columns, and write notes. A note such as
  "One row per order. Amounts are in US dollars." makes answers better. **Explain with AI** drafts them.
- **Privacy rules.** Hide what looks like an email address, phone number, card number, bank account or IP
  address wherever it appears, or text that fits a pattern of your own. Hide columns by name in every
  table. Or write a rule for the AI in words, which guides it but does not lock anything.
- **Preview.** See a table the way the AI sees it.

Columns whose names look private, such as `email`, `salary` or `birth_date`, start out masked. Elmu goes by
the name alone, so check the list: a column called `notes` may hold private text too.

People see no source until an admin [grants it to them](people.md#roles).

## Data files

CSV, TSV, Parquet, JSON, JSON Lines and Excel files become tables in [DuckDB](https://duckdb.org), which is
built into Elmu.

**One table from many files.** Files in `key=value` folders, such as
`events/year=2024/month=01/part-0.parquet`, become one table with `year` and `month` as columns. Files whose
paths differ only in numbers, such as `daily-sales/2026-11-01.csv`, become one table with a `source_file`
column. Any other file is a table of its own.

**Always current.** Elmu keeps a copy in its data folder and downloads only the files that changed, checked
at most every 5 minutes. A question uses the copy that is there while a newer one loads.

**A bad file is left out, not its table.** The source's **Files** tab lists it with the reason.

**Known dates.** Elmu notes the first and last day in each table, so the AI says when a question is about
days the files don't cover, instead of answering zero.

<details>
<summary><b>How loading works, and how fast it is</b></summary>

- **Parquet is read where it is.** It needs no second copy, so a new day of files is ready in seconds.
- **Only what changed is loaded again.** Each table has its own small database. One that only gained files
  keeps its rows and reads just the new ones. A folder of more than 400 CSV or TSV files is loaded in
  chunks of about 300, so a corrected file loads its chunk again, not the whole folder.
- **Loading runs in the background.** The first time, each table can be asked about as soon as it is
  loaded. Later loads keep the old tables until the new ones are ready. A first load that stops, as when
  Elmu restarts, carries on from the tables it had finished.
- **Names can change; settings stay.** When a second daily file turns `sales_2026_11_01` into `sales`, the
  table keeps its sharing, masked columns and notes. New tables are added, not shared.

Measured on a bucket of 2.6 GB: 73 million rows of Parquet in 365 daily folders, plus 3,000 small CSV files.
`bench/run.sh` repeats it.

| | Time |
| --- | --- |
| First load | about 1¾ minutes, or 3 with one unreadable CSV file |
| A new day of files | about 2½ seconds |
| A corrected CSV file | about 5 seconds |
| A check with nothing changed | under a second |
| Most questions | under a second |
| The heaviest question, over all 73 million rows | 2 to 5 seconds |
| Ten people asking the heaviest one at the same moment | all answered within a minute |

Peak memory was about 3 GB. Each small CSV file costs about 30 ms, so a few large files load much faster
than many small ones.

</details>

### Limits

| | |
| --- | --- |
| Data files in one source | 10,000 files and 20 GB |
| One CSV or Parquet file | 20 GB |
| One Excel or JSON file | 100 MB, because it is read into memory |
| A question on files | 2 minutes, its wait for a turn included |
| Memory for questions on one source | 2 GB, then DuckDB works on disk |

The source's total size, the time and the memory can be changed under **Settings → Data and storage**.

> [!IMPORTANT]
> The copies of data files are stored as they are, **not masked**. Masking applies to what questions
> return. Whoever can read Elmu's data folder can read the files.

## Documents

PDF, Word, PowerPoint, web pages, Markdown and text files are read in the background and split into short
passages the AI searches, so it can answer from policies, contracts and reports.

- Up to 10,000 documents of 20 MB each, the newest first.
- Email addresses, phone numbers, card and bank account numbers, and anything the source's privacy rules
  hide, are masked **before** the text is stored.
- On the **Files** tab, choose which folders to read or skip. Elmu looks for changes every hour.
- Pausing the source removes what was read.

Images and archives are listed too, so the AI can say which files there are.
