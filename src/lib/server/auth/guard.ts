import { json, redirect, type RequestEvent } from '@sveltejs/kit';
import type { Handle } from '@sveltejs/kit/hooks';
import type { Db } from '#lib/server/db/client.js';
import { validateAccessToken } from '#lib/server/access-tokens.js';
import type { AuthConfig } from './config.js';
import { deleteSessionCookie, sessionCookieName, setSessionCookie } from './cookies.js';
import { loginUrl } from './return-to.js';
import { validateSessionToken } from './session.js';

/**
 * Routes reachable without a session: the login flow itself, the health
 * check, and Calendar Links (`/cal/…`, authenticated by the secret in their URL).
 */
export function isPublicPath(pathname: string): boolean {
	return (
		pathname === '/healthz' ||
		pathname === '/auth' ||
		pathname.startsWith('/auth/') ||
		pathname === '/cal' ||
		pathname.startsWith('/cal/')
	);
}

/**
 * Whether an Access Token (`Authorization: Bearer`) is accepted on this request: only on what the
 * CLI uses (ADR 0006, ADR 0007), and on `DELETE /api/cli/token`, where it revokes itself.
 * Everywhere else, such as Calendar Links, the Language choice, Access Token management and pages,
 * a bearer token is ignored and only the session cookie counts.
 */
export function acceptsAccessToken(method: string, pathname: string): boolean {
	const under = (path: string) => pathname === path || pathname.startsWith(`${path}/`);
	return (
		under('/api/lists') ||
		under('/api/tasks') ||
		pathname === '/api/undo' ||
		pathname === '/api/priority' ||
		pathname === '/api/agenda' ||
		(method === 'DELETE' && pathname === '/api/cli/token')
	);
}

/** Reachable anonymously although under `/api/`: the CLI exchanging its code for a token. */
function isAnonymousEndpoint(method: string, pathname: string): boolean {
	return method === 'POST' && pathname === '/api/cli/token';
}

/** The token of an `Authorization: Bearer <token>` header, if there is one. */
function bearerToken(request: Request): string | undefined {
	const match = /^Bearer +(\S+) *$/i.exec(request.headers.get('authorization') ?? '');
	return match?.[1];
}

type AuthEvent = Pick<
	RequestEvent,
	'url' | 'request' | 'cookies' | 'locals' | 'isDataRequest' | 'isRemoteRequest'
>;

/**
 * Resolves `locals.user` and `locals.session` from the session cookie,
 * sliding the session's expiry forward when it's due. Where an Access Token is accepted (see
 * {@link acceptsAccessToken}) and the request carries one, the User comes from it instead, and
 * `locals.accessTokenId` names it; an unknown or revoked one leaves the request anonymous.
 */
export function authenticate(event: AuthEvent, db: Db, config: AuthConfig): void {
	event.locals.user = null;
	event.locals.session = null;
	event.locals.accessTokenId = null;
	event.locals.languagePreference = 'automatic';

	const bearer = acceptsAccessToken(event.request.method, event.url.pathname)
		? bearerToken(event.request)
		: undefined;
	if (bearer !== undefined) {
		const result = validateAccessToken(db, bearer);
		if (!result) return;
		event.locals.user = result.user;
		event.locals.accessTokenId = result.accessTokenId;
		event.locals.languagePreference = result.languagePreference;
		return;
	}

	const token = event.cookies.get(sessionCookieName(config));
	if (!token) return;

	const result = validateSessionToken(db, token);
	if (!result) {
		deleteSessionCookie(event.cookies, config);
		return;
	}

	event.locals.user = result.user;
	event.locals.session = result.session;
	event.locals.languagePreference = result.languagePreference;
	if (result.extended) {
		setSessionCookie(event.cookies, config, token, result.session.expiresAt);
	}
}

/**
 * What an unauthenticated request to a protected route gets: page navigations
 * (including SvelteKit's client-side data requests) are sent to the login page
 * with a `returnTo`, everything else (form posts, API calls, remote functions)
 * gets a 401.
 */
export function rejectUnauthenticated(event: AuthEvent): Response {
	const method = event.request.method;
	const wantsPage =
		event.isDataRequest ||
		((method === 'GET' || method === 'HEAD') &&
			!event.isRemoteRequest &&
			!event.url.pathname.startsWith('/api/') &&
			(event.request.headers.get('accept') ?? '').includes('text/html'));

	if (wantsPage) {
		// `redirect()` rather than a plain 303 response, so SvelteKit turns it
		// into a client-side redirect for data requests.
		redirect(303, loginUrl(event.url.pathname + event.url.search));
	}

	return json({ message: 'Not signed in' }, { status: 401 });
}

/** The `handle` hook: authenticate every request, then guard everything that isn't public. */
export function createAuthHandle(deps: { db: () => Db; config: () => AuthConfig }): Handle {
	return async ({ event, resolve }) => {
		authenticate(event, deps.db(), deps.config());

		if (
			!event.locals.user &&
			!isPublicPath(event.url.pathname) &&
			!isAnonymousEndpoint(event.request.method, event.url.pathname)
		) {
			return rejectUnauthenticated(event);
		}

		return resolve(event);
	};
}
