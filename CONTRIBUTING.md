# Contributing

Thank you for helping. Bug reports, fixes, documentation and support for more databases are all welcome.
For a larger change, open an issue first, so nobody works in vain.

## Report a bug

[Open an issue](https://github.com/indev-id/elmu/issues/new) with the version (**Settings → Server**), what
you did, what you expected and what happened. Leave out passwords, keys and real data. A security problem
goes [here](SECURITY.md) instead.

## Run it

You need Docker. This builds Elmu from your copy and starts it at http://localhost:3568:

```bash
docker compose up -d --build
```

The server is in `src` (Rust), the pages in `web/src` (React), and the database changes in `migrations`.

## Check your change

All server tests, with real databases:

```bash
docker compose -f compose.test.yaml run --rm test
docker compose -f compose.test.yaml down
```

Browser tests, against a throwaway Elmu with a stand-in AI, so they need no key and touch nothing else:

```bash
docker compose -f e2e/compose.yaml run --rm --build tests
docker compose -f e2e/compose.yaml down -v
```

To see that a styling change moves nothing it should not, record every page with the old build and with the
new one, then compare them element by element:

```bash
LOOKS=before docker compose -f e2e/compose.yaml run --rm tests
LOOKS=after docker compose -f e2e/compose.yaml run --rm --build tests
cd e2e && node looks-diff.mjs before after
```

## What must stay true

- Elmu never changes a source. Every query goes through `src/sources/guard.rs`.
- A masked value never leaves the source.
- A new kind of source comes with tests against a real server, a check that turns down logins that can
  write, and steps for making one that can only read.
- A migration that was released is never edited. Add a new one.
- Text that people read is short and plain.

## Styles

Styles for a page go in a `Page.module.css` file beside it. `web/src/styles.css` holds the shared pieces:
buttons, fields, layout and colours. In a module, write a shared class as `:global(.btn)` and a shared
animation as `global(fade)`.

## Pictures

The GIFs in the documentation are recorded from the real app, with the demo shop and a stand-in AI whose
words are scripted in `e2e/standin-ai.py`. After a visible change, record them again. This needs ffmpeg:

```bash
sh e2e/record.sh
```

## Licence

What you contribute is shared under the [AGPL-3.0-only](LICENSE), like the rest of Elmu.
