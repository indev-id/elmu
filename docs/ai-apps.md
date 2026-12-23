# AI apps (MCP)

Ask your data from Claude, ChatGPT, Cursor, VS Code and other apps that speak
[MCP](https://modelcontextprotocol.io). The app looks things up as you, in only the sources you pick. The
app's own AI does the thinking, so Elmu's AI key is not used.

> [!IMPORTANT]
> What the app looks up goes to that app and its AI provider. Masked values stay masked there too.

## Connect one

Open **Developers** in Elmu. It shows the address, which ends in `/mcp`, and the steps for each app. For
Claude Code:

```bash
claude mcp add --transport http elmu https://elmu.example.com/mcp
```

Then type `/mcp` in Claude Code, choose **elmu** and **Authenticate**. Your browser opens Elmu, where you
approve the app and pick its sources.

Claude and ChatGPT on the web connect from their own servers, so Elmu needs a
[public https address](server.md#a-public-address). Claude Code, Cursor and VS Code also work with
`http://localhost:3568/mcp` on the same computer.

Any other app works if it speaks MCP over Streamable HTTP and signs in with OAuth. Apps that take only a
fixed key cannot connect yet.

## What an app can do

| Tool | What it does |
| --- | --- |
| `list_sources` | Lists the sources you picked |
| `describe_source` | Shows tables, columns and notes |
| `run_query` | Runs one read-only query, up to 200 rows |
| `search_files` | Searches documents |
| `read_document` | Reads a document in parts |
| `list_files` | Lists files |

Everything goes through the same checks as Elmu's own chat: read-only queries, masked columns, privacy rules
and your own access. A source that is paused, or that you may no longer use, stops working at once.

## Stop one

Disconnect it on the same page. An admin can disconnect anyone's app under **People and access**, or turn AI
apps off for everyone on the **Developers** page. Each lookup is in the activity log with the app's name.
