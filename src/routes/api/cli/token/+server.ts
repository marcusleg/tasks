import { error, json } from '@sveltejs/kit';
import { revokeAccessToken } from '#lib/server/access-tokens.js';
import { authorizationCodes, InvalidCodeError } from '#lib/server/cli-authorization.js';
import { getDb } from '#lib/server/db.js';
import { readJson, requiredString } from '#lib/server/http.js';
import { userScope } from '#lib/server/scope.js';
import type { RequestHandler } from './$types';

/**
 * Anonymous: the CLI exchanges the code from the approval page and its PKCE verifier for an
 * Access Token (ADR 0006). `{ code, code_verifier }` → `{ token }`. An unknown, used or expired
 * code, or the wrong verifier, gets a 400.
 */
export const POST: RequestHandler = async ({ request }) => {
	const body = await readJson(request);
	const code = requiredString(body, 'code');
	const verifier = requiredString(body, 'code_verifier');
	try {
		return json({ token: authorizationCodes.exchange(getDb(), code, verifier) });
	} catch (cause) {
		if (cause instanceof InvalidCodeError) error(400, cause.message);
		throw cause;
	}
};

/**
 * Revokes the Access Token the request came with (`tasks logout`). Takes no session. Like every
 * DELETE from outside the browser, it needs `content-type: application/json`: SvelteKit refuses a
 * DELETE without a content type unless its `Origin` is the app's.
 */
export const DELETE: RequestHandler = ({ locals }) => {
	if (!locals.accessTokenId) error(401, 'Not signed in with an Access Token');
	revokeAccessToken(userScope(locals), locals.accessTokenId);
	return new Response(null, { status: 204 });
};
