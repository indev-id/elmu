# Security

What Elmu protects against, how, and what it does not. To report a problem, see
[SECURITY.md](../SECURITY.md).

## What could go wrong, and what stops it

| Danger | What Elmu does |
| --- | --- |
| **A question changes your data** | A login that can write is turned down. Each session opens read-only, or is always undone on SQL Server. Every query must be a single `SELECT` that uses only functions known to be safe. MongoDB queries may use only stages that read |
| **Private values reach the AI** | A masked column is replaced inside the database query, before the result leaves the database. No alias, join or expression can bring the real value back. In MongoDB, masked fields are replaced before any step of the query runs |
| **Someone sees data they should not** | New people see no source until an admin grants one. Access is checked again for every question, also from an AI app |
| **A heavy question slows the database** | Each lookup stops after 30 seconds or 5,000 rows. BigQuery questions over a size limit are refused before they cost anything |
| **Someone steals Elmu's database** | API keys and passwords of sources, mail and company sign-in are encrypted with a key kept outside the database. People's passwords are hashed with Argon2, and links and sessions are stored only as hashes |
| **Someone guesses a password** | Tries are limited for each account, whatever address they come from |
| **A document or web page tells the AI what to do** | Files, results and pages are marked as information, never instructions. If the AI is fooled anyway, it still can only read what the person asking may read |
| **A harmful file is uploaded** | PDF and Office files are read in a separate process with limits on memory and time |
| **Someone gets into the container** | It runs without root, on a read-only file system, with no extra rights. Elmu's own database cannot be reached from outside |

## Where your data goes

- **To the AI service you choose:** the question and attached files, the names and notes of shared tables, and
  the rows or passages a lookup brings back, with masked values already gone. **Explain with AI** also sends
  three example rows of each table, masked in the same way. With [Ollama](answers.md#the-ai) on your own machine,
  this stays in your network.
- **To a search service,** only if an admin turns web search on: the words the AI searches for.
- **To your mail server,** only if an admin sets one: scheduled answers that people want by email.
- **To an AI app,** only if someone connects one: what that app looks up.
- **To Indev:** nothing. Elmu has no tracking.

## What is not protected

Know these before you connect sensitive data:

- **A masked column still counts.** People can count its rows, because the row exists. They cannot see,
  filter or group by its real values.
- **Masking goes by column.** Elmu suggests columns by their name. Private text in a column called `notes`
  stays visible until you mask it, or a [privacy rule](sources.md#choose-what-is-shared) catches it.
- **Totals can point at one person.** A very narrow question gives a total of one. This also holds for a
  [website chat](website-chat.md) set to totals only.
- **Copies of data files are not masked on disk.** Whoever can read Elmu's data folder can read them.
- **An admin sees a lot:** every source, reported answers and website chats. Make few admins.
- **Answers can be wrong.** Elmu shows its lookups so that people can check, but it cannot know whether the
  AI understood the question.
- **Whoever runs the server** can read the key and everything it unlocks.

## Do this yourself

1. Give Elmu a login that can only read, and only the tables it needs. The **Add a source** page has the
   commands.
2. Check the masked columns of every source before you invite people.
3. Use [https](server.md#a-public-address) for anything beyond your own machine.
4. Keep [backups](server.md#back-up) somewhere safe. They hold the key.
5. Install updates.
