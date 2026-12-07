# The CLI signs in through a loopback flow of our own

The `tasks` CLI acts as one User through an Access Token (CONTEXT.md → Access Token). It gets one through `tasks login`: the CLI listens on a random `127.0.0.1` port and opens the browser at Tasks. The User signs in through the usual OIDC login if needed and approves on a page Tasks always shows. Tasks then redirects to the loopback address with a single-use code, which the CLI exchanges, with its PKCE verifier, for the Access Token. The flow has the shape of OAuth's authorization code with PKCE, but Tasks is not a general OAuth server. The CLI is its only client, so there is no client registration and there are no refresh tokens. Tasks stores only a hash of the Access Token. The token never expires on its own, reaches only the endpoints the CLI uses, and is listed in Settings for revoking.

## Considered Options

- **Tokens created in Settings and pasted into the CLI**: simpler. Rejected in favour of a sign-in that needs no copying of secrets; scripts and agents on the same machine use the CLI's stored login.
- **The OIDC provider issues the CLI's tokens** (device flow or loopback against the provider): rejected. It needs a provider that does device flow or token audiences for Tasks, plus changes to the provider's configuration. Tasks also couldn't list or revoke the tokens.
- **Tasks as a full OAuth 2.1 authorization server**: this is what an MCP server would have needed. Rejected along with MCP: it means client registration or metadata documents, refresh-token rotation and SSRF-safe fetching, all for one client.

## Consequences

- A machine without a browser can't sign in. A device-code flow or tokens created in Settings would be needed for that, and both are out of scope for now.
- The approval page always appears, so a link or a local process can't mint a token silently.
- Being removed from `OIDC_ALLOWED_GROUP` doesn't revoke Access Tokens, just as it doesn't end browser sessions. The User has to revoke them in Settings.
