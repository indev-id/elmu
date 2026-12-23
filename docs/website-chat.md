# Chat on your website

Put an AI assistant on any website, such as a help centre or an internal tool. An admin makes one under
**Developers → Chat embed**. Other people's browsers must reach Elmu, so it needs a
[public https address](server.md#a-public-address).

## Set it up

| | |
| --- | --- |
| **Look** | Colour, corners, side of the page, light or dark, title, first message, starting questions, logo |
| **Answers** | What it is for, its tone, which sources it may look up (or none), totals only or single records, web search, attached files |
| **Knowledge** | Your own documents, such as an FAQ: written in Markdown or uploaded as PDF, Word, PowerPoint, Excel or text. Up to 50, and 400,000 characters together |
| **Access** | The websites it may appear on, and whether anyone may use it or only visitors your website signs in |

## Install it

Paste one line before `</body>`. The **Install** tab has it with your own key, and steps for React, Next.js,
WordPress and Google Tag Manager:

```html
<script src="https://elmu.example.com/embed.js" data-key="w_…" async></script>
```

The page can then call `Elmu.open()` and `Elmu.close()`.

### Visitors your website signs in

Your server signs a short-lived JWT (HS256) with the widget's secret, and the page passes it on:

```js
window.Elmu = window.Elmu || []
Elmu.push(['identify', token])
```

| In the token | |
| --- | --- |
| `sub` | The visitor's id |
| `name` | Their name, if you want the assistant to greet them |
| `exp` | When it ends: at most a day ahead. An hour is plenty |

The **Install** tab has the code for Node.js, Python and PHP. Never put the secret in the page itself.

## How it is kept safe

- **Only on your websites.** The browser refuses to draw the widget anywhere else, and Elmu checks the site
  again when a chat starts.
- **Limits.** Questions for each visitor in an hour and for the whole widget in a day, and the longest
  question, set for each widget. Each address is limited too, so a new visitor id does not start over.
- **Visitors cannot change its rules.** The assistant's own rules come first, and documents, files and
  results are marked as information, never instructions. An answer that starts repeating its instructions is
  withdrawn and recorded.
- **Less to give away.** Visitors never see queries or the names of sources. Tables show at most 50 rows.
  Masking and privacy rules apply as everywhere else.
- **On the record.** Admins can read every conversation. Turning a widget off ends its chats at once.

> [!IMPORTANT]
> "Totals only" is a rule for the AI, not a lock. A very narrow question can still give one person's figure
> as a total of one. On a public website, connect only sources whose figures may be public, or use documents
> alone.
