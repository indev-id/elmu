# Asking and answers

What people can do with an answer, and what an admin can set about the AI.

## Ask

Write a question the way you would ask a colleague. Elmu looks it up, answers in words, and shows a chart
or table when that helps. Then you can:

- **Open a lookup** to see the query, and the rows it brought back.
- **Switch** a chart to a table, or save its rows as CSV.
- **Attach** images or documents to a question.
- **Choose sources** under the question box, when you want only some of them.
- **Share** the chat: with anyone who has the link, with a password, or only with people you choose. The
  link opens a read-only copy. Later messages stay private until you update the link.

Check anything that matters. The AI can misread a question or a column, which is why each answer shows how
it was found.

## This looks wrong

![A person reports an answer, and an admin writes the correction](images/correct.gif)

Under any answer, **This looks wrong** tells an admin what seems off. The admin sees the question, the
answer and its lookups under **Reported answers**, replies, and can write a correction, such as "Revenue
leaves out refunds". The AI follows corrections in later answers about the same sources. Each one can be
changed or turned off.

## Saved questions and schedules

![A question is saved and put on a weekly schedule](images/schedule.gif)

**Save question**, under an answer, keeps it under **Saved questions**. **Ask now** looks it up again, so
the answer is always current. Saved questions are personal.

**Schedule** has Elmu ask it for you every day, on weekdays, every week or every month, at a time in your
own time zone. The answer arrives as a chat, and by email if you want. A person can have up to 20 schedules.

### Email

An admin adds a mail server under **Settings → Email**: Gmail, Microsoft 365 or any SMTP server. **Send me a
test** checks it. Without one, scheduled answers still arrive in Elmu.

## The AI

On the **AI engine** page an admin chooses the model that answers. Several can be saved; the primary one is
used.

- **Services:** Anthropic, OpenAI, Google, OpenRouter, Mistral, Groq, xAI, and any other that speaks
  OpenAI's API.
- **On your own machine:** [Ollama](https://ollama.com). Then no question or result leaves your network.

The model must be able to use tools. Small local models often answer worse, so try your own questions on one
before you rely on it.

### Rules

Say what Elmu is for, what it must never do, and how it should answer. The AI is told the rules with every
question, also in [AI apps](ai-apps.md). Rules guide the AI but do not lock anything. To keep data away from
it, [mask it](sources.md#choose-what-is-shared).

### Web search

Off until an admin turns it on. With an Anthropic model, the AI can use Anthropic's own search, which
Anthropic bills. With any model, it can use a search service:

- [Brave Search](https://brave.com/search/api/) or [Tavily](https://tavily.com), with an API key.
- Your own [SearXNG](https://docs.searxng.org), with JSON results on (`search.formats: [html, json]`).

Searches can be kept to certain sites, or away from them. With a service, the AI can also read a page it
found or that the question links to. Elmu fetches only public addresses. Each search shows in the answer
with its links, and is recorded in the activity log.
