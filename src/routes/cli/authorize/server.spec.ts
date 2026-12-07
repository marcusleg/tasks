import { isHttpError, isRedirect, type RequestEvent } from '@sveltejs/kit';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import { getAccessTokens } from '#lib/server/access-tokens.js';
import { authorizationCodes, codeChallengeFor } from '#lib/server/cli-authorization.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';

let db: Db;
vi.mock('#lib/server/db.js', () => ({ getDb: () => db }));

const { actions, load } = await import('./+page.server');

const verifier = 'a-verifier-of-at-least-forty-three-characters';
const fields = {
	port: '53682',
	state: 'the-state',
	code_challenge: codeChallengeFor(verifier),
	name: 'alice@laptop'
};

let alice: User;

beforeEach(() => {
	db = createTestDb();
	alice = insertUser(db, 'alice');
});

function event(params: Record<string, string>, method = 'GET') {
	const query = new URLSearchParams(params);
	const url = new URL(`http://localhost/cli/authorize?${method === 'GET' ? query : ''}`);
	return {
		url,
		locals: { user: alice, session: null, accessTokenId: null },
		request: new Request(url, method === 'GET' ? {} : { method, body: query })
	} as unknown as RequestEvent;
}

/** What the action or load threw: a redirect's location or an error's status. */
async function outcome(run: () => unknown) {
	try {
		return { returned: await run() };
	} catch (cause) {
		if (isRedirect(cause)) return { status: cause.status, location: new URL(cause.location) };
		if (isHttpError(cause)) return { status: cause.status };
		throw cause;
	}
}

describe('the approval page', () => {
	it('shows what the CLI asks for', async () => {
		const result = await outcome(() => (load as (e: RequestEvent) => unknown)(event(fields)));

		expect(result.returned).toEqual({
			request: {
				port: 53682,
				state: 'the-state',
				codeChallenge: fields.code_challenge,
				name: 'alice@laptop'
			}
		});
	});

	it.each([
		['no port', { ...fields, port: '' }],
		['a host instead of a port', { ...fields, port: 'evil.example' }],
		['no challenge', { ...fields, code_challenge: '' }],
		['no name', { ...fields, name: '' }]
	])('refuses a request with %s', async (_, params) => {
		const result = await outcome(() => (load as (e: RequestEvent) => unknown)(event(params)));

		expect(result.status).toBe(400);
	});

	it('hands Allow’s code to the CLI’s loopback listener', async () => {
		const result = await outcome(() => actions.allow(event(fields, 'POST') as never));

		expect(result.status).toBe(303);
		const location = result.location!;
		expect(location.origin).toBe('http://127.0.0.1:53682');
		expect(location.pathname).toBe('/callback');
		expect(location.searchParams.get('state')).toBe('the-state');
		const code = location.searchParams.get('code')!;
		expect(authorizationCodes.exchange(db, code, verifier)).toMatch(/^tasks_/);
	});

	it('sends Cancel back as access_denied, creating no token', async () => {
		const result = await outcome(() => actions.cancel(event(fields, 'POST') as never));

		expect(result.status).toBe(303);
		expect(result.location?.href).toBe(
			'http://127.0.0.1:53682/callback?error=access_denied&state=the-state'
		);
		expect(getAccessTokens({ db, userId: alice.id })).toEqual([]);
	});

	it('refuses tampered form fields instead of redirecting', async () => {
		const result = await outcome(() =>
			actions.allow(event({ ...fields, port: 'evil.example:80' }, 'POST') as never)
		);

		expect(result.status).toBe(400);
	});
});
