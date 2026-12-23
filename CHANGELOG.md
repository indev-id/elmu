# Changelog

## Unreleased

- **SQL Server and BigQuery** as sources.
- **Company sign-in** with Google, Microsoft Entra ID, Okta or any OpenID Connect service.
- **This looks wrong:** people report an answer, and an admin's correction guides the next ones.
- **Saved questions**, asked again with one click or on a schedule, with the answer in Elmu and by email.
- **Settings pages** for the workspace, sign-in, email, storage and limits, and **Branding** for your own
  name, logo and colour.
- **People and access** shows the company accounts and AI apps of each person, and can remove them or sign
  the person out everywhere.
- Stricter checks on database queries, sign-in and uploaded files. Updating is recommended.
- The limits on history, files and BigQuery can also be set in `.env`.
- The Docker image is also on Docker Hub, as `indevid/elmu`.
- Documentation of its own, in [docs](docs/getting-started.md).

## 0.1.0

The first release: questions about PostgreSQL, MySQL, MariaDB, MongoDB and files in S3-compatible storage,
with charts, tables, masking, sharing, a chat for websites and an MCP server for AI apps.
