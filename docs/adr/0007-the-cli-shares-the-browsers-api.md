# The CLI shares the browser's API, kept in step by version

The `tasks` CLI (Rust, in `cli/`) calls the same JSON endpoints under `/api/` as the browser (ADR 0003), authenticated with an Access Token (ADR 0006) instead of the session cookie. The API gains reads the pages never needed: Lists with counts, a List's Tasks, one Task, the Priority View and the Agenda. These compute the views on the server with the same domain modules the pages use. They accept a Task or List by full id, by unique id prefix, or (for Lists) by name, and they return a `shortId` with each Task and List. The CLI deserialises the existing shapes (`SerializedTask`, `TaskChanges`) and ignores fields it doesn't use. Nothing promises those shapes: `/api` stays outside the release contract. Instead, server and CLI share one version, and every `/api` answer carries a `Tasks-Version` header. The CLI warns when its major.minor differs.

## Considered Options

- **A separate public API (`/api/v1/`)** shaped for clients, versioned, and part of the release contract: rejected as more code for one client that ships in lockstep with the server.
- **An OpenAPI document** that both sides are generated or tested from: rejected for an API of about a dozen endpoints. The Rust types are written by hand, and the e2e tests that run the binary against the built app catch drift.

## Consequences

- A change to an endpoint can break the CLI. The change and the CLI's fix land in the same PR, and the e2e suite runs both.
- A User who upgrades the server but not the CLI (or the other way round) gets a warning, and may get errors until they match.
- The internal fields of `SerializedTask` are visible to anyone holding an Access Token. They grant nothing beyond what the token already allows.
- The time zone travels as it already does: `timeZone` in the body of a POST, and `?timeZone=` on GET and DELETE.
