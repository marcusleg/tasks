import { revokeAccessToken } from '#lib/server/access-tokens.js';
import { notFound } from '#lib/server/http.js';
import { userScope } from '#lib/server/scope.js';
import type { RequestHandler } from './$types';

/**
 * Revokes an Access Token from Settings; the CLI signed in with it gets a 401 from its next
 * request. Takes the session only: the auth guard ignores bearer tokens here.
 */
export const DELETE: RequestHandler = ({ locals, params }) => {
	if (!revokeAccessToken(userScope(locals), params.id)) {
		notFound('Access Token', 'access_token_not_found');
	}
	return new Response(null, { status: 204 });
};
