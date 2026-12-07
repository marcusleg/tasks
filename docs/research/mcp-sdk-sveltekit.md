# How the MCP TypeScript SDK mounts in SvelteKit

Research for [#119](https://github.com/marcusleg/tasks/issues/119) (map: [#117](https://github.com/marcusleg/tasks/issues/117)). Researched 2026-12-07 against the sources listed at the end; each claim names its source as [S#]. Claims marked **(spike)** were checked with the throwaway spike on this branch (see "Spike" below).

## Answer in short

Use SDK **v2** (`@modelcontextprotocol/server` 2.4.0), which implements spec **2026-07-28**. Its `createMcpHandler(factory)` returns a web-standard `fetch(Request) => Promise<Response>`, so the whole MCP endpoint is one `src/routes/mcp/+server.ts` that does `return handler.fetch(request, { authInfo })`. No Node `req`/`res` adapter, Express or body middleware is involved. The endpoint is **stateless**: each request gets a fresh `McpServer` built for the caller, and 2025-era clients are served the same way by default. That fits one Node process behind a reverse proxy with nothing to configure. The app's `handle` guard has to let `/mcp` and its discovery document through anonymously, because the endpoint does its own bearer-token check and its 401 has to carry an OAuth challenge. SvelteKit's CSRF check never fires for MCP's `application/json` POSTs. The SDK covers only the **resource-server** half of OAuth: bearer verification, protected resource metadata and per-tool scope checks. It has no authorization-server helpers for v2.

## 1. Current spec and SDK

- **Spec:** the latest revision is **2026-07-28** [S1, S2]. Its main changes compared with 2025-11-25 [S2]:
  - Protocol-level sessions and `Mcp-Session-Id` are gone.
  - The `initialize` handshake is gone. Every request carries its protocol version and client capabilities in `_meta`, and the new `server/discover` RPC advertises what the server supports.
  - The HTTP GET stream and `resources/subscribe` are replaced by `subscriptions/listen`.
  - SSE resumability (`Last-Event-ID`) is removed.
  - Server-initiated requests (elicitation, sampling, roots) are replaced by "multi round-trip requests" (`input_required` results).
  - Roots, Sampling and Logging are deprecated.
  - Dynamic Client Registration is deprecated in favour of Client ID Metadata Documents.
- **SDK:** the `main` branch is **v2**, "the stable release line, implementing the 2026-07-28 MCP spec". It is published as split packages [S3]. Latest releases are dated 2026-10-23 [S4]:
  - `@modelcontextprotocol/server` **2.4.0**: everything Tasks needs.
  - `@modelcontextprotocol/client` 2.4.0: for tests and e2e.
  - `@modelcontextprotocol/node` 2.1.2: Node `IncomingMessage`/`ServerResponse` adapter. **Not needed** for SvelteKit.
  - `@modelcontextprotocol/express`, `/hono`, `/fastify`: framework adapters. Not needed.
  - `@modelcontextprotocol/server-legacy`: a frozen copy of v1's SSE transport and authorization-server helpers. Deprecated and Express-only [S5].
- **v1** (`@modelcontextprotocol/sdk` 1.32.2) lives on the `v1.x` branch. It gets bug fixes and security updates "for at least six months after the v2 release (2026-07-27)" [S3]. A new server should start on v2.
- `@modelcontextprotocol/server` depends on `zod` (v4) at runtime. Tool schemas take any Standard Schema library [S3, S6]. Tasks would add `zod` (or Valibot) as a direct dependency for tool input schemas.

## 2. Stateless vs sessions, for one Node process behind a reverse proxy

- `createMcpHandler` runs the factory **once per HTTP request**, holds nothing between requests, and "scales horizontally as-is" [S7, S8].
- In the 2026-07-28 era there is no session to choose: "the 2026-07-28 revision is per-request and has no `Mcp-Session-Id`" [S8].
- **2025-era clients** are served by default too (`legacy: 'stateless'`). Each legacy POST, `initialize` included, is answered by a fresh instance with a session-less transport [S9, S10]. Legacy GET (standalone SSE stream) and DELETE (session termination) get `405`, which is what the spec says a 2026-only server SHOULD answer [S1 §Backward Compatibility, S9]. **(spike)** Both a 2025-era client (`initialize` handshake) and a 2026-era client (`server/discover`) connected to the same `/mcp` and called tools.
- Sessions exist only on the hand-wired 2025 transport (`NodeStreamableHTTPServerTransport` / `WebStandardStreamableHTTPServerTransport` with `sessionIdGenerator`). They need a session map, idle eviction and an event store [S8]. In 2025-era stateless mode they would only buy server-to-client requests (elicitation, sampling) and the GET notification stream. A tools-only server needs neither.
- **Verdict:** stateless, i.e. the default `createMcpHandler`. One process behind a reverse proxy needs no sticky sessions and no shared store. Restarting the process loses nothing except requests in flight.
- **Reverse proxy:** a response is a single JSON or SSE body. It upgrades to SSE only when a handler emits a notification (for example progress) before its result. `responseMode: 'json'` pins plain JSON [S7]. The SDK sets `Cache-Control: no-cache, no-transform` and `X-Accel-Buffering: no` on SSE responses **(spike)**, so nginx won't buffer them. Other proxies must not buffer `text/event-stream` either.

## 3. Mounting: `+server.ts`, not Node middleware

- `handler.fetch` is "a web-standard `(Request) => Promise<Response>`" [S7]. The docs mount it with `export default handler` on Workers, Deno and Bun [S11]. A SvelteKit `RequestHandler` has the same shape: `({ request }) => handler.fetch(request, { authInfo })`. The response body may be an SSE `ReadableStream`, and adapter-node streams it through. **(spike)** Progress notifications reached the client over SSE through SvelteKit.
- The handler reads and bounds the body itself (4 MiB default, `maxRequestBodySize`) [S12]. adapter-node's own `BODY_SIZE_LIMIT` (512 KB by default) applies first. Neither matters for tool calls.
- The SDK serves MCP on whatever path it is mounted at [S11]. The spec requires one endpoint path that supports POST [S1]. `/mcp` is conventional.
- Exporting only `POST` is enough. SvelteKit answers unexported methods with `405` and an `Allow` header [S13]. The spike also exported `fallback` to forward GET and DELETE to the SDK, which answers them with 405 itself.
- `@modelcontextprotocol/node`'s `toNodeHandler` is only for Express, Fastify or plain `node:http` [S7]. It would only matter if MCP ran outside SvelteKit's router, for example in a custom adapter-node server, and nothing calls for that.
- **Per-User scoping:** the factory receives `{ era, authInfo, requestInfo }`, and tool handlers read the same `AuthInfo` as `ctx.http.authInfo` [S7, S14]. Build the `McpServer` per request around the User resolved from the token (their `UserScope`). Keep the database handle at module scope, as the docs advise [S7]. **(spike)** A value put into `AuthInfo.extra` by the verifier arrived in both the factory and the tool handler.
- `handler.close()` aborts exchanges in flight on shutdown [S7]. This is optional for a stateless endpoint.

## 4. Interaction with `handle` (auth guard) and SvelteKit's CSRF check

**Auth guard** (`src/lib/server/auth/guard.ts`):

- Today every path outside `/healthz`, `/auth/…` and `/cal/…` needs a session cookie. An anonymous POST gets `json({ message: 'Not signed in' }, 401)` with no `WWW-Authenticate` header.
- An MCP client finds the authorization server through exactly that 401. The challenge must carry `WWW-Authenticate: Bearer … resource_metadata="…"`, and the spec requires servers to serve RFC 9728 protected resource metadata [S15 §Overview 4, S14]. So the guard has to treat as public:
  - `/mcp`, which authenticates by bearer token inside the route (or in a dedicated MCP branch of `handle`);
  - `/.well-known/oauth-protected-resource/mcp`, the path-aware RFC 9728 location for a resource at `/mcp` [S14, S16];
  - optionally `/.well-known/oauth-authorization-server`, if Tasks serves or mirrors authorization-server metadata (depends on #118 / #120).
- The spike opened all of `/.well-known/`. A real change should list exact paths.
- **(spike)** SvelteKit routes a `src/routes/.well-known/…/+server.ts` directory without complaint. The route scanner has no dot-directory filter [S17].
- `/mcp` must **not** accept the session cookie as auth. The spec says MCP servers "MUST only accept tokens that are valid for use with their own resources" and "MUST NOT accept or transit any other tokens" [S15 §Token Handling]. `authenticate()` still runs on every request and fills `locals.user` from a cookie if one is present. The MCP route should ignore that and rely only on the bearer token.
- The language `handle` doesn't affect `/mcp`. Whether tool text follows the User's Language is a separate ticket.

**CSRF / origin check:**

- SvelteKit runs its CSRF check in `respond()` **before** `handle`, in production builds only [S18]. It rejects a POST, PUT, PATCH or DELETE only when all of these hold [S19]:
  - the content type could skip a CORS preflight: none, `application/x-www-form-urlencoded`, `multipart/form-data`, `text/plain` or `text/ping`;
  - `Origin` differs from the app's own origin;
  - `Origin` isn't in `csrf.trustedOrigins`.
- The app's own origin is `paths.origin` or `request.url`'s origin [S19]. adapter-node builds `request.url` from the `ORIGIN` env var, which Tasks already requires.
- MCP clients must POST JSON with `Accept: application/json, text/event-stream` [S1 §Sending Messages]. So **MCP traffic never trips the check**, whether `Origin` is missing (server-side clients such as claude.ai's backend or Claude Code) or foreign. **(spike)** A JSON POST without `Origin` reached the handler. A `text/plain` POST got `403`. A body-less DELETE without `Origin` got SvelteKit's `403 Cross-site DELETE form submissions are forbidden` instead of the SDK's 405, which is harmless: a stateless server never hands out a session id, and clients only send DELETE when they have one. No `csrf` config change is needed.
- **The spec's own Origin rule is separate:** servers "MUST validate the `Origin` header … If the `Origin` header is present and invalid, servers MUST respond with HTTP 403" [S1 §Security]. `createMcpHandler` does no Host or Origin validation [S7, S10], and SvelteKit's check doesn't cover JSON. Put the SDK's `originValidationResponse(request, [hostname of ORIGIN])` in front of the handler. It lets requests without `Origin` through and rejects foreign ones with 403 [S11]. **(spike)** `Origin: https://evil.example` got 403.
- `hostHeaderValidationResponse` defends localhost-bound servers against DNS rebinding [S7]. With mandatory bearer auth on a public host it adds little, and behind a proxy the `Host` header may be the internal one. Leave it out unless there's a reason.

## 5. SDK auth helpers (all in `@modelcontextprotocol/server`, web-standard)

The SDK treats the MCP server as an OAuth **resource server**: "it verifies access tokens that an authorization server issued, and it never issues them" [S14]. Exported helpers [S6]:

- **`requireBearerAuth({ verifier, requiredScopes?, resourceMetadataUrl?, expectedResource? })`** returns a gate: `await gate(request)` resolves to the verified `AuthInfo` or to a ready-to-return challenge `Response` [S14, S20].
  - A missing, malformed or expired token gets `401 invalid_token`. A token missing a required scope gets `403 insufficient_scope`. Both carry `WWW-Authenticate: Bearer …, resource_metadata="…"`. **(spike)** observed exactly this.
  - `verifier.verifyAccessToken(token)` is the one function Tasks writes. It returns `{ token, clientId, scopes, expiresAt, resource?, extra? }`, or throws `OAuthError(InvalidToken)` for a token it rejects [S14, S21].
  - Tokens without `expiresAt` are rejected [S14].
  - With `expectedResource` set, the verifier must report the token's audience in `AuthInfo.resource`. This is the spec's audience check [S14, S15 §Token Handling].
- `verifyBearerToken` and `bearerAuthChallengeResponse` are the same check split into two steps [S20].
- **Protected resource metadata:**
  - `getOAuthProtectedResourceMetadataUrl(new URL(ORIGIN + '/mcp'))` gives `…/.well-known/oauth-protected-resource/mcp`.
  - `oauthMetadataResponse(request, { oauthMetadata, resourceServerUrl, scopesSupported?, resourceName? })` serves the RFC 9728 document (`resource`, `authorization_servers: [issuer]`, …) plus a mirror of the authorization server's RFC 8414 metadata at `/.well-known/oauth-authorization-server`. It handles CORS and 405, and returns `undefined` for other paths.
  - `buildOAuthProtectedResourceMetadata` builds the document for routing of your own. It requires an HTTPS issuer outside localhost [S16].
  - All three need the authorization server's metadata object as input, so they work whichever authorization server #118 / #120 picks. **(spike)** The document was served from a `.well-known` `+server.ts`.
- **Per-tool scopes:** `registerTool(name, { scopeChallenge: requireScopes('…') }, …)` answers `403 insufficient_scope` before the handler runs [S14]. Only relevant if Tasks ever has more than one scope. Narrower permissions per connection are out of scope in #117.
- **Origin/Host:** `originValidationResponse`, `hostHeaderValidationResponse` and the localhost presets [S6, S11].
- **Authorization server:** v2 has **nothing**. "The Authorization Server helpers (`mcpAuthRouter`, `ProxyOAuthServerProvider`, …) are frozen in `@modelcontextprotocol/server-legacy/auth`. Use a dedicated identity provider for new servers" [S14]. That package is deprecated, takes `express` as a peer dependency, and is described as "Deprecated; use StreamableHTTP and a dedicated OAuth server in production" [S5]. It is not a fit for SvelteKit. If Tasks has to be its own authorization server (#120), the SDK won't build it.

## Sketch (what the real route would look like)

```ts
// src/routes/mcp/+server.ts
export const POST: RequestHandler = async ({ request }) => {
	const rejected = originValidationResponse(request, [appHostname]);
	if (rejected) return rejected;
	const auth = await gate(request); // requireBearerAuth({ verifier, resourceMetadataUrl, expectedResource })
	if (auth instanceof Response) return auth;
	return mcpHandler.fetch(request, { authInfo: auth }); // factory builds McpServer for auth's User
};
```

## Spike

These files are on this branch only and are never merged:

- `src/lib/server/mcp-spike.ts`: the handler, a fake verifier (the static token `spike-token`), and two tools (`whoami`, and `count_slowly` to force SSE).
- `src/routes/mcp/+server.ts`.
- `src/routes/.well-known/oauth-protected-resource/mcp/+server.ts`.
- `/mcp` and `/.well-known/` added to `isPublicPath`.
- `spike/mcp-client.ts`: an SDK client that runs in both eras.

Verified on `npm run build` plus `node build` (adapter-node, production, so the CSRF check is active), with `@sveltejs/kit` 3.4.1 from the lockfile and `@modelcontextprotocol/server`/`client` 2.4.0. `npm run check` passes.

| Probe                                              | Result                                                                                                         |
| -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| POST `/mcp`, no token                              | 401, `WWW-Authenticate: Bearer error="invalid_token", …, resource_metadata=".../oauth-protected-resource/mcp"` |
| GET `/.well-known/oauth-protected-resource/mcp`    | 200, `{"resource":"http://localhost:3999/mcp","authorization_servers":[…],…}`                                  |
| POST with `Origin: https://evil.example`           | 403 (SDK origin check)                                                                                         |
| POST `text/plain`, no Origin                       | 403 (SvelteKit CSRF)                                                                                           |
| GET `/mcp`                                         | 405                                                                                                            |
| DELETE `/mcp`, no body, no Origin                  | 403 (SvelteKit CSRF); with JSON content type or same Origin: 405                                               |
| SDK client, default mode (2025 `initialize`)       | era `legacy`; `tools/list`, `tools/call` OK; progress over SSE `[1,2,3]`; `AuthInfo` in factory and handler    |
| SDK client, `versionNegotiation: { mode: 'auto' }` | era `modern`; same results                                                                                     |
| SDK client without token                           | `SdkHttpError` carrying the 401 body                                                                           |

## Not verified / open

- Which protocol era claude.ai custom connectors and Claude Code speak today. The default dual-era handler serves both, so this doesn't change the mounting, but #118 should confirm it against the real clients.
- CORS for browser-based MCP clients (for example a browser-hosted inspector): the MCP endpoint sends no CORS headers. claude.ai connectors call from Anthropic's servers and Claude Code isn't a browser, so neither needs CORS.
- Where the token verifier gets its truth (a JWT from an external authorization server, introspection, or tokens Tasks issues itself) is for #118 / #120.

## Sources

- **[S1]** MCP spec 2026-07-28, Transports → Streamable HTTP: https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1df64b25288f208a4a5f82558f968197053e2cf2/docs/specification/2026-07-28/basic/transports/streamable-http.mdx (rendered: https://modelcontextprotocol.io/specification/2026-07-28/basic/transports)
- **[S2]** MCP spec 2026-07-28, Key Changes: https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1df64b25288f208a4a5f82558f968197053e2cf2/docs/specification/2026-07-28/changelog.mdx
- **[S3]** TypeScript SDK README (`main`, commit `5ee54ee`): https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/README.md, and Packages: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/docs/get-started/packages.md
- **[S4]** npm registry, `npm view` on 2026-12-07: `@modelcontextprotocol/server` 2.4.0, `client` 2.4.0, `node` 2.1.2, `sdk` 1.32.2. GitHub releases: https://github.com/modelcontextprotocol/typescript-sdk/releases
- **[S5]** `packages/server-legacy/package.json` (description, `express` peer dependency): https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/server-legacy/package.json
- **[S6]** `packages/server/src/index.ts` (public exports): https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/server/src/index.ts
- **[S7]** SDK docs, Serve over HTTP: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/docs/serving/http.md
- **[S8]** SDK docs, Sessions, state, and scaling: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/docs/serving/sessions-state-scaling.md
- **[S9]** SDK docs, Support legacy clients: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/docs/serving/legacy-clients.md
- **[S10]** `createMcpHandler.ts` (module doc, `CreateMcpHandlerOptions`, `legacyStatelessFallback`): https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/server/src/server/createMcpHandler.ts
- **[S11]** SDK docs, Serve on web-standard runtimes: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/docs/serving/web-standard.md
- **[S12]** `requestBody.ts` (`DEFAULT_MAX_REQUEST_BODY_SIZE = 4 * 1024 * 1024`): https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/server/src/server/requestBody.ts
- **[S13]** SvelteKit 3.5.0 `src/runtime/server/endpoint.js` (`mod[method] || mod.fallback`, `method_not_allowed`): https://github.com/sveltejs/kit/blob/main/packages/kit/src/runtime/server/endpoint.js; docs: https://svelte.dev/docs/kit/routing#server
- **[S14]** SDK docs, Require authorization: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/docs/serving/authorization.md
- **[S15]** MCP spec 2026-07-28, Authorization: https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1df64b25288f208a4a5f82558f968197053e2cf2/docs/specification/2026-07-28/basic/authorization/index.mdx
- **[S16]** `oauthMetadata.ts`: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/server/src/server/middleware/oauthMetadata.ts
- **[S17]** SvelteKit 3.5.0 `src/core/sync/create_manifest_data/index.js` (route walk): https://github.com/sveltejs/kit/blob/main/packages/kit/src/core/sync/create_manifest_data/index.js
- **[S18]** SvelteKit 3.5.0 `src/runtime/server/respond.js` (CSRF check before hooks, skipped in dev): https://github.com/sveltejs/kit/blob/main/packages/kit/src/runtime/server/respond.js
- **[S19]** SvelteKit 3.5.0 `src/runtime/server/csrf.js` (`is_csrf_forbidden`, `can_skip_preflight`, `get_self_origin`): https://github.com/sveltejs/kit/blob/main/packages/kit/src/runtime/server/csrf.js; config docs: https://svelte.dev/docs/kit/configuration#csrf
- **[S20]** `bearerAuth.ts` (web-standard `requireBearerAuth`, `verifyBearerToken`): https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/server/src/server/middleware/bearerAuth.ts
- **[S21]** `AuthInfo` type: https://github.com/modelcontextprotocol/typescript-sdk/blob/5ee54ee30ddc00a914a3d981880f87fdce0e6246/packages/core-internal/src/types/types.ts
- adapter-node `ORIGIN` / `PROTOCOL_HEADER` / `HOST_HEADER` / `BODY_SIZE_LIMIT`: https://svelte.dev/docs/kit/adapter-node
