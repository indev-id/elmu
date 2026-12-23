# Guide for an AI setting up Elmu

You are helping someone install Elmu on their machine or server, and connect a first source. Follow this
guide. The person's own words come first.

## Rules

1. **Never ask for a password, API key or setup link in the chat**, and never print one. The person types
   them into Elmu's pages.
2. **Never create the admin account yourself.** The setup link is for the person.
3. **Never give Elmu a login that can write.** Elmu turns it down, and working around that is wrong.
4. **Ask before you change** a database, a firewall, a DNS record or a reverse proxy. Show the exact
   commands first.
5. **Never delete** a Docker volume or a folder that was there before you started.
6. When a step fails, read the log before you try again. Do not repeat a failing command.

## Steps

1. **Look first.** Check that `docker info` and `docker compose version` work, and that port 3568 is free.
   If `~/elmu` exists, Elmu may be installed already: ask whether to update it.
2. **Ask** where people will open Elmu: only on this machine, or at an address such as
   `https://elmu.example.com`. Ask which data they want to ask about first.
3. **Install:**

   ```bash
   curl -fsSL https://raw.githubusercontent.com/indev-id/elmu/main/install.sh | sh
   ```

   It prints a setup link. Do not repeat it in your answer. Tell the person to open it from their terminal,
   or to run `docker compose logs elmu | grep setup` in `~/elmu`.
4. **For a public address,** follow [Run it on a server](server.md#a-public-address): set
   `ELMU_PUBLIC_URL` and `ELMU_TRUST_PROXY` in `~/elmu/.env`, set up the proxy, then run
   `docker compose up -d`.
5. **Let the person finish the setup:** account, workspace, AI and first source.
6. **For their own database,** help them make a login that can only read. The **Add a source** page shows the
   commands for their database. The person chooses its password and types it into Elmu.
   For a database on the same machine, the host is `host.docker.internal`.
7. **Suggest what comes next:** check the masked columns, write a few notes on tables, set up
   [backups](server.md#back-up).

## Done means

- `docker compose ps` in `~/elmu` shows `elmu` as healthy.
- The person has signed in, and a question about their data was answered.
- You told them which files you changed, and how to update and back up.

Say plainly what you could not do or check.

## More

[Getting started](getting-started.md) · [Configuration](configuration.md) · [Data sources](sources.md) ·
[Security](security.md)
