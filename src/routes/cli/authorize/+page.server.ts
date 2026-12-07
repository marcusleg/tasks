import { error, redirect } from '@sveltejs/kit';
import { InvalidInputError } from '#lib/domain/validation.js';
import {
	authorizationCodes,
	callbackUrl,
	parseAuthorizeRequest,
	type AuthorizeRequest
} from '#lib/server/cli-authorization.js';
import { requireUser } from '#lib/server/scope.js';
import type { Actions, PageServerLoad } from './$types';

/** The request from the query or the form, or a 400: a malformed one never redirects anywhere. */
function read(get: (key: string) => string | null): AuthorizeRequest {
	try {
		return parseAuthorizeRequest(get);
	} catch (cause) {
		if (cause instanceof InvalidInputError) error(400, cause.message);
		throw cause;
	}
}

/** Sends the browser back to the CLI's loopback listener. */
function toCli(request: AuthorizeRequest, result: Parameters<typeof callbackUrl>[1]): never {
	// SvelteKit 3 refuses external redirects unless their origin is allowed explicitly.
	const url = callbackUrl(request, result);
	redirect(303, url, { external: [new URL(url).origin] });
}

/**
 * The approval page of `tasks login` (ADR 0006): `?port&state&code_challenge&name`. It always
 * asks, so a link or a local process can't get an Access Token without the User's knowing. The
 * auth guard has already sent a signed-out User through the login and back here.
 */
export const load: PageServerLoad = ({ locals, url }) => {
	requireUser(locals);
	return { request: read((key) => url.searchParams.get(key)) };
};

async function formRequest(request: Request): Promise<AuthorizeRequest> {
	const form = await request.formData();
	return read((key) => {
		const value = form.get(key);
		return typeof value === 'string' ? value : null;
	});
}

export const actions: Actions = {
	allow: async ({ locals, request }) => {
		const user = requireUser(locals);
		const authorize = await formRequest(request);
		toCli(authorize, { code: authorizationCodes.create(user.id, authorize) });
	},
	cancel: async ({ locals, request }) => {
		requireUser(locals);
		toCli(await formRequest(request), { error: 'access_denied' });
	}
};
