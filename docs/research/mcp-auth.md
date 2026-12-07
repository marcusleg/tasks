# What auth do the MCP spec and the reference clients require?

Research for [#118](https://github.com/marcusleg/tasks/issues/118) (map [#117](https://github.com/marcusleg/tasks/issues/117)). Sources read on 2026-12-07. Each claim cites the page it comes from; anything not confirmed in a primary source is marked **uncertain**.

## Answer in brief

- The current MCP spec (revision **2026-07-28**) makes authorization optional, but if a server does HTTP auth it is an **OAuth 2.1 resource server**: it MUST serve RFC 9728 Protected Resource Metadata naming at least one authorization server (AS), answer unauthenticated requests with `401` + `WWW-Authenticate`, and accept only access tokens issued **for itself** (audience-bound via RFC 8707). [S1, S2, S4]
- The AS can be "hosted with the resource server or a separate entity". It must speak OAuth 2.1 with PKCE, publish RFC 8414 or OIDC discovery metadata with `code_challenge_methods_supported`, and give the client a client ID. The spec's preferred way is now **Client ID Metadata Documents (CIMD)**; **Dynamic Client Registration (DCR) is deprecated** as of 2026-07-28 but still allowed; pre-registration is the third option. [S1, S3, S4, S5]
- **claude.ai** (web, Desktop, mobile, Cowork) and **Claude Code** share one auth stack and support: OAuth with CIMD, OAuth with DCR, OAuth with a client ID (and optional secret) the user enters, and **static request headers** (e.g. `Authorization: Bearer …`). Client credentials grants are not supported. [S6, S7, S8]
- A **generic** external OIDC provider can't be assumed to work as the AS directly. It only works if that provider (a) lets Claude get a client ID (CIMD, DCR, or a client the User registers by hand), (b) issues access tokens audience-bound to Tasks' MCP URL (RFC 8707 or a provider-specific audience mapping), (c) issues tokens Tasks can verify (JWT/RFC 9068 + JWKS, or RFC 7662 introspection), (d) advertises S256 PKCE, and (e) is reachable from Anthropic's egress range. Plain OIDC Core guarantees none of (a)-(c). Of the providers checked, recent Pocket ID meets all of them; Keycloak only with experimental features; authentik has DCR but not yet CIMD; Authelia has neither yet. To support _any_ OIDC provider, Tasks has to be **its own AS** in front of the provider: it reuses its existing OIDC login to authenticate the User, then issues its own tokens.

## 1. What the MCP spec requires (revision 2026-07-28)

The latest revision is 2026-07-28; the previous one was 2025-11-25. [S1, S9]

### Of the MCP server (resource server)

- Authorization is OPTIONAL. When an HTTP transport supports it, it SHOULD follow the authorization spec. [S1]
- MCP servers MUST implement OAuth 2.0 Protected Resource Metadata (RFC 9728). The document MUST include `authorization_servers` with at least one AS. [S1, S2]
- Discovery: the server MUST either put `resource_metadata="…"` in the `WWW-Authenticate` header of its `401`, or serve the document at a well-known URI: `/.well-known/oauth-protected-resource/<mcp-path>` or `/.well-known/oauth-protected-resource`. Clients MUST support both and prefer the header. [S2, S10]
- The server SHOULD include `scope="…"` in the `WWW-Authenticate` challenge. Without it, clients request all of the metadata's `scopes_supported`. `scopes_supported` is meant to be the minimal set for basic use. Servers SHOULD NOT list `offline_access` there. [S1]
- Clients send `Authorization: Bearer <token>` on **every** HTTP request. Tokens MUST NOT be in the query string. [S1]
- The server MUST validate access tokens (OAuth 2.1 §5.2) and MUST check that they were issued **specifically for it as audience** (RFC 8707 §2). Invalid or expired tokens get `401`, insufficient scope gets `403` with `error="insufficient_scope"`. It MUST NOT accept or pass on any other tokens. If it calls upstream APIs it uses separate tokens and MUST NOT pass through the client's token. [S1, S4]
- The server's canonical URI (e.g. `https://tasks.example.com/mcp`) is the RFC 8707 `resource` value. Clients MUST send it in both the authorization and token requests, "regardless of whether authorization servers support it". [S1, S11]

### Of the authorization server

- What the AS is and where it runs is out of scope: "It may be hosted with the resource server or a separate entity." [S1]
- It MUST implement OAuth 2.1 for confidential and public clients, and MUST offer RFC 8414 metadata or OpenID Connect Discovery 1.0. Clients try `/.well-known/oauth-authorization-server` first, then `/.well-known/openid-configuration` (with the path-insertion and appending variants for issuers that have a path). The document's `issuer` MUST equal the issuer the client used. [S1, S2]
- PKCE: clients MUST refuse to proceed if `code_challenge_methods_supported` is absent from the metadata. An AS using OIDC Discovery MUST include it. Clients use S256. [S4]
- All AS endpoints MUST use HTTPS. Redirect URIs must be `localhost` or HTTPS and match exactly. [S4]
- It SHOULD issue short-lived access tokens and MUST rotate refresh tokens for public clients. [S4]
- It SHOULD send `iss` in authorization responses (RFC 9207); clients MUST check a present `iss`. This is new in 2026-07-28. [S1, S9]
- Client registration, in the client's order of preference: [S3]
  1. **Pre-registered** client information, if the client has it. Clients SHOULD let the user enter a client ID/secret.
  2. **CIMD**, if the AS metadata says `client_id_metadata_document_supported: true`. The `client_id` is an HTTPS URL to a JSON document. The AS fetches it, checks that its `client_id` equals the URL, and checks the `redirect_uri` against its `redirect_uris`. Both clients and AS SHOULD support CIMD.
  3. **DCR** (RFC 7591), if the AS has a `registration_endpoint`. **Deprecated** as of 2026-07-28, kept for at least 12 months for backwards compatibility. [S3, S9]
  4. Ask the user.

### What the spec says about static tokens

The spec defines only the OAuth flow above; it has no "API key" mechanism. Because authorization is optional, a server that checks its own bearer token without OAuth discovery isn't forbidden, but it is outside the spec's authorization section, and spec-following clients won't know how to obtain such a token. **Interpretation, not a spec statement.** [S1]

## 2. What the reference clients implement

Anthropic says the same auth stack serves claude.ai, Claude Desktop, Claude mobile, Claude Code and Cowork. [S6]

### Supported auth types (claude.ai custom connectors)

| Type                                         | claude.ai custom connector                               | Notes                                                                                                                                                                                                                                                       |
| -------------------------------------------- | -------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| OAuth + CIMD ("Claude's OAuth client")       | Yes, the recommended option                              | Used only if the AS metadata has `client_id_metadata_document_supported: true` **and** `"none"` in `token_endpoint_auth_methods_supported` (public client, PKCE only); otherwise Claude falls back to DCR. [S6, S8]                                         |
| OAuth + DCR ("Automatic registration")       | Yes                                                      | Needs `registration_endpoint`. Registers a new client on every fresh connection. [S6, S7]                                                                                                                                                                   |
| OAuth + own client ("Your own OAuth client") | Yes: the user enters a client ID and optionally a secret | Redirect URI `https://claude.ai/api/mcp/auth_callback`. Without a secret Claude acts as a public client. [S6, S7]                                                                                                                                           |
| Static request headers / API key             | Yes on Free, Pro, Max, Ultra, Team and Enterprise        | Header names `authorization`, `x-api-key`, `x-auth-token` are allowed; others need approval from Anthropic. On Team/Enterprise one Owner enters the value **for everyone in the org**, so Anthropic says not to use it to identify the user there. [S6, S7] |
| None                                         | Yes                                                      | [S6]                                                                                                                                                                                                                                                        |

Other claude.ai details that matter:

- Sign-in starts only on HTTP `401` with `WWW-Authenticate`. A `WWW-Authenticate` on `200`, or a tool error wrapped in `200`, doesn't trigger it. A `403` triggers re-auth only with `error="insufficient_scope"`. [S6, S8]
- Claude uses only the **first** entry of `authorization_servers`. [S6]
- The metadata's `resource` must equal the MCP URL exactly as the user entered it, path included. [S6]
- Claude always sends PKCE S256. It requests the `401`'s `scope`, otherwise `scopes_supported`, and appends `offline_access` when the AS lists it. [S6]
- Token refresh: proactively up to 5 minutes before expiry, and reactively on `401`. An expired refresh token must return `invalid_grant`. The token endpoint must accept form-urlencoded bodies. Discovery, registration and token endpoints have 10 s to answer; refresh gets 30 s. [S6]
- Requests come **from Anthropic's infrastructure** (`160.79.104.0/21`), not from the user's device. The MCP server must be reachable from the public internet on 443, **and so must the AS's discovery and token endpoints**. [S6, S7]
- Auth settings can't be changed after a connector is added; the user removes it and adds it again. [S7]
- claude.ai caches discovery metadata for about 5 minutes, per URL, globally. [S8]
- **Uncertain:** the `client_id` URL that the hosted apps (as opposed to Claude Code) use for CIMD isn't given on the pages read.

### Claude Code

- Remote servers: `claude mcp add --transport http <name> <url>`. [S12]
- **Static headers:** `--header "Authorization: Bearer …"` or `headers` in `.mcp.json` (with `${VAR}` expansion), or a `headersHelper` command that produces headers at connect time. If a configured `Authorization` header is rejected, Claude Code reports a failure and **doesn't fall back to OAuth**. [S12]
- **OAuth:** run `/mcp` or `claude mcp login <name>`. A `401`/`403` marks the server for sign-in. Tokens are stored and refreshed automatically. `claude -p` and SDK runs can't complete OAuth interactively. [S12]
- **CIMD:** Claude Code's client ID is `https://claude.ai/oauth/claude-code-client-metadata`: a public client (`token_endpoint_auth_method: "none"`) with redirect URIs `http://localhost/callback` and `http://127.0.0.1/callback`, and grants `authorization_code` and `refresh_token`. It uses an ephemeral port, so the AS must match loopback redirects **ignoring the port** for both `localhost` and `127.0.0.1`. [S6, S8, S13]
- **DCR** is used when CIMD isn't advertised. [S6, S12]
- **Pre-registered client:** `--client-id`, `--client-secret` (prompted, or `MCP_CLIENT_SECRET`), and `--callback-port` to pin the redirect to `http://localhost:PORT/callback` for providers that need an exact match. [S12]
- `oauth.authServerMetadataUrl` in `.mcp.json` skips discovery and points at an AS metadata URL directly (HTTPS only); `oauth.scopes` pins the scopes it requests. [S12]
- The v2 runtime only sends credentials to HTTPS (or loopback) token endpoints, and fails if the authorization response names an unexpected issuer. [S12]
- Claude Code runs on the user's machine, so unlike claude.ai it can reach servers on a private network. (Inferred from S8's local test instructions.)

## 3. Can the existing OIDC provider be the authorization server directly?

The spec allows a separate AS [S1], and Claude can use one on another host [S6]. The protected resource metadata would point `authorization_servers` at `OIDC_ISSUER`, and Tasks would only validate tokens. For that to work with both reference clients, the provider must:

1. **Register Claude without manual setup**, via CIMD (with `none` auth) or DCR, or the User must create an OAuth client at the provider by hand and paste its ID into claude.ai / Claude Code. For Claude Code that client needs a port-agnostic loopback redirect or a fixed `--callback-port`. [S3, S6, S12]
2. **Bind the access token to Tasks' MCP URL.** Clients send `resource=<MCP URL>`; Tasks MUST reject tokens not issued for it. [S1, S4] Plain OIDC providers often ignore `resource` and audience access tokens to the client (or not at all).
3. **Issue a token Tasks can verify**: a JWT access token (RFC 9068) checked against the JWKS, or RFC 7662 introspection. In OIDC Core the access token is opaque to the relying party, and the userinfo endpoint proves nothing about audience. [S8 recommends either JWT checks of `iss`/`aud`/`exp` or introspection]
4. **Advertise `code_challenge_methods_supported`** (S256). [S4, S6]
5. **Be reachable from Anthropic's egress range** for discovery and token requests (claude.ai only). [S6]

Status of the providers Tasks users are likely to run (as of their latest releases):

| Provider             | CIMD                                                                                   | DCR                                           | RFC 8707 audience                                                                                          | Verdict                                                  |
| -------------------- | -------------------------------------------------------------------------------------- | --------------------------------------------- | ---------------------------------------------------------------------------------------------------------- | -------------------------------------------------------- |
| Pocket ID (v2.19.3)  | Yes since v2.12.0; admins can auto-grant APIs to CIMD clients since v2.13.0 [S14, S15] | **Won't do** ("deprecated in the spec") [S16] | Yes: tokens requested with `resource` get `aud = [resource, issuer]`, RFC 9068 with `client_id` [S14, S17] | Works directly, given an "API" set up for Tasks' MCP URL |
| Keycloak (26.6–26.8) | **Experimental** (`--features=cimd` + client policy) [S18]                             | Yes [S18]                                     | **Experimental** (`--features=resource-indicators`), or an audience-mapper workaround [S18]                | Works with experimental flags and manual realm setup     |
| authentik (2026.11)  | Not yet (open issue #27431) [S19]                                                      | Yes (added 2026) [S19]                        | **Uncertain**: no RFC 8707 feature found; RFC 9068 tokens still an open request [S19]                      | Unclear; audience binding unverified                     |
| Authelia (roadmap)   | Not mentioned in the roadmap [S20]                                                     | Planned (Beta 8, v4.40.0, in progress) [S20]  | Takes `resource`/`audience` with exact match per its docs (**not verified in depth**) [S20]                | Not today without manual client registration             |

So "a generic external OIDC provider" **can't** be assumed to act as the AS. Using it directly also means:

- Tasks would only see a token. It couldn't list or revoke connections in Settings (in scope for #117); those live in the provider's admin UI, and only if the provider shows them.
- `OIDC_ALLOWED_GROUP` checks would need the `groups` claim in the **access token** (provider-specific), or a lookup of an existing Tasks User by `iss`+`sub`.
- The provider has to be internet-reachable for claude.ai, even if today only the User's browser needs to reach it.

### Alternative: Tasks as its own authorization server

With this approach, Tasks serves its own AS metadata (`issuer` = `ORIGIN`), `/authorize` (which signs the User in through the **existing** OIDC login and `OIDC_ALLOWED_GROUP` check, then shows a consent page), `/token`, and CIMD support (plus DCR if older clients matter). It issues its own tokens bound to the MCP URL. This is the pattern Anthropic's example server uses ("the example is its own" issuer) [S8], and the spec allows it [S1]. It works with any OIDC provider, Tasks owns the list of connections and revocation, and only Tasks has to be publicly reachable. The cost is implementing an AS: authorization code + PKCE, refresh-token rotation, CIMD fetching with SSRF protection, port-agnostic loopback matching, a consent screen that shows the redirect host, `iss` in responses. [S3, S4, S6, S8]

### Alternative: per-User static tokens

Tasks could also mint a per-User secret in Settings, which the User pastes as `Authorization: Bearer …` (claude.ai "API key"/request header, Claude Code `--header`). Both clients support this. [S6, S7, S12] It's per-User on claude.ai Free/Pro/Max/Ultra but **shared across the org** on Team/Enterprise [S6], lives outside the spec's OAuth flow, and has no expiry or refresh unless Tasks adds them.

## 4. Side findings that affect later tickets

- **2026-07-28 made MCP stateless**: no `initialize` handshake and no `Mcp-Session-Id`; protocol version and capabilities travel in each request's `_meta`; new required `server/discover`; new required `Mcp-Method`/`Mcp-Name` headers. **Uncertain:** which protocol revision claude.ai and Claude Code speak today, and whether the TypeScript SDK version Tasks would use supports 2026-07-28. [S9]
- Claude's "Lazy authentication" lets some tools work before sign-in. Not relevant for Tasks, where every tool is per-User. [S8]

## Sources

- [S1] MCP spec 2026-07-28, Authorization: https://modelcontextprotocol.io/specification/latest/basic/authorization
- [S2] MCP spec 2026-07-28, Authorization Server Discovery: https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/authorization-server-discovery
- [S3] MCP spec 2026-07-28, Client Registration: https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/client-registration
- [S4] MCP spec 2026-07-28, Authorization Security Considerations: https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/security-considerations
- [S5] OAuth Client ID Metadata Document draft: https://datatracker.ietf.org/doc/html/draft-ietf-oauth-client-id-metadata-document-00
- [S6] Anthropic, Authentication for connectors: https://claude.com/docs/connectors/building/authentication
- [S7] Anthropic, Add a connector that isn't in the directory: https://claude.com/docs/connectors/custom/remote-mcp
- [S8] Anthropic, Lazy authentication for MCP servers: https://claude.com/docs/connectors/building/lazy-authentication
- [S9] MCP spec 2026-07-28, Key Changes: https://modelcontextprotocol.io/specification/2026-07-28/changelog
- [S10] RFC 9728, OAuth 2.0 Protected Resource Metadata: https://datatracker.ietf.org/doc/html/rfc9728
- [S11] RFC 8707, Resource Indicators for OAuth 2.0: https://www.rfc-editor.org/rfc/rfc8707
- [S12] Claude Code docs, Connect Claude Code to tools via MCP: https://code.claude.com/docs/en/mcp
- [S13] Claude Code's Client ID Metadata Document: https://claude.ai/oauth/claude-code-client-metadata
- [S14] Pocket ID CHANGELOG (v2.10.0 "OAuth APIs with scoped permissions", v2.12.0 CIMD and RFC 9068 tokens, v2.13.0 auto-grant APIs to CIMD clients): https://github.com/pocket-id/pocket-id/blob/main/CHANGELOG.md
- [S15] Pocket ID #1525 (CIMD) and #1683 (automatic resource grants for MCP): https://github.com/pocket-id/pocket-id/issues/1525, https://github.com/pocket-id/pocket-id/issues/1683
- [S16] Pocket ID #1517 (DCR, closed as not planned): https://github.com/pocket-id/pocket-id/issues/1517
- [S17] Pocket ID #1640 (RFC 9068 `client_id` claim; describes `aud = [resource, issuer]`): https://github.com/pocket-id/pocket-id/issues/1640
- [S18] Keycloak, Integrating with Model Context Protocol: https://www.keycloak.org/securing-apps/mcp-authz-server
- [S19] authentik issues #27431 (CIMD, open), #8751 (DCR, completed 2026-07-30), #22070 (RFC 9068 tokens, open): https://github.com/goauthentik/authentik/issues/27431
- [S20] Authelia OpenID Connect 1.0 roadmap: https://www.authelia.com/roadmap/active/openid-connect-1.0-provider/
