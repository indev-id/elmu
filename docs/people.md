# People and sign-in

Who can use Elmu, what each may ask about, and how they sign in.

## Roles

| Role | What they can do |
| --- | --- |
| **Admin** | Everything: every source, people, the AI and settings |
| **Member** | Asks about the sources an admin grants. None at first |
| **Viewer** | Opens chats that others share. Asks nothing |

## Invite people

Under **People and access**, invite someone with a role and the sources they may ask about. Elmu shows a link
to send them, which works for 7 days. Click a person to:

- change their role or sources;
- make a link for a new password, which works once, within a day;
- see the company accounts they signed in with and the AI apps they connected, and remove either;
- **sign them out everywhere**, or **turn them off**, which keeps them out and keeps their chats.

Removing a company account does not block anyone: they can sign in with it again. To keep someone out, turn
them off.

## Company sign-in

People can use their company account instead of a password for Elmu. Set it up under **Settings → Sign-in**.

First set [`ELMU_PUBLIC_URL`](server.md#a-public-address) to the address people open Elmu at, because the
provider sends people back only to that address.

1. **Choose the provider:** Google, Microsoft Entra ID, Okta, or any other OpenID Connect service, such as
   Keycloak, Authentik, Auth0 or Zitadel. Each page has the steps for that provider.
2. **Register Elmu there** as a web app, with the redirect address Elmu shows:
   `https://elmu.example.com/auth/sso/callback`.
3. **Paste what it gives you:** the client ID and secret, and also the tenant ID for Microsoft, your Okta
   domain, or the issuer for another service.
4. **Test it.** **Check these** asks the provider whether it accepts the ID and secret. **Try signing in**
   goes through a real sign-in in a small window, and says what would happen to that account. It signs
   nobody in to Elmu.
5. **Choose who can join:** only people you invite, or anyone with an email at your company's domains, as a
   member or a viewer.

Elmu matches people to their account by email the first time. You can set up several providers and switch
between them with one click; one is in use at a time.

**Only admins use passwords** makes everyone else sign in through the provider, while admins keep a way in
if it is down. Elmu never sees anyone's company password.

## Your own name and logo

Under **Settings → Branding**, give the system your own name, logo (PNG, JPEG or WebP) and colour. They show
on the sign-in page, on every page and in browser tabs, and the AI goes by that name. **Reset** goes back to
Elmu's look.

A small "© Elmu" line, with a link to the source code, stays at the foot of the pages.
