import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import {
	getAccessTokens,
	issueAccessToken,
	validateAccessToken
} from '#lib/server/access-tokens.js';
import {
	authorizationCodes,
	CODE_TTL_MS,
	codeChallengeFor,
	parseAuthorizeRequest
} from '#lib/server/cli-authorization.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';

let db: Db;
vi.mock('#lib/server/db.js', () => ({ getDb: () => db }));

const { POST, DELETE } = await import('./+server');

let alice: User;
const verifier = 'a-verifier-of-at-least-forty-three-characters';

beforeEach(() => {
	db = createTestDb();
	alice = insertUser(db, 'alice');
});

afterEach(() => {
	vi.useRealTimers();
});

/** A code as the approval page's Allow hands it out. */
function approve(): string {
	const request = parseAuthorizeRequest(
		(key) =>
			({
				port: '53682',
				state: 's',
				code_challenge: codeChallengeFor(verifier),
				name: 'alice@laptop'
			})[key] ?? null
	);
	return authorizationCodes.create(alice.id, request);
}

type Event = Parameters<typeof POST>[0];

/** Calls the endpoint; SvelteKit's `error()` comes back as its status and body. */
async function call(
	handler: typeof POST,
	event: Partial<App.Locals> & { body?: object }
): Promise<{ status: number; body: unknown }> {
	const { body, ...locals } = event;
	const request = new Request('http://localhost/api/cli/token', {
		method: body ? 'POST' : 'DELETE',
		headers: body ? { 'content-type': 'application/json' } : {},
		body: body && JSON.stringify(body)
	});
	try {
		const response = await handler({
			locals: { user: null, session: null, accessTokenId: null, ...locals },
			request
		} as unknown as Event);
		return {
			status: response.status,
			body: response.status === 204 ? null : await response.json()
		};
	} catch (cause) {
		const { status, body } = cause as { status: number; body: unknown };
		return { status, body };
	}
}

describe('POST /api/cli/token', () => {
	it('exchanges a code and its verifier for an Access Token', async () => {
		const code = approve();

		const result = await call(POST, { body: { code, code_verifier: verifier } });

		expect(result.status).toBe(200);
		const { token } = result.body as { token: string };
		expect(token).toMatch(/^tasks_[A-Za-z0-9_-]{43}$/);
		expect(validateAccessToken(db, token)?.user.id).toBe(alice.id);
	});

	it('answers a wrong verifier with 400', async () => {
		const code = approve();

		const result = await call(POST, { body: { code, code_verifier: 'x'.repeat(43) } });

		expect(result).toMatchObject({ status: 400, body: { message: 'Invalid or expired code' } });
		expect(getAccessTokens({ db, userId: alice.id })).toEqual([]);
	});

	it('answers a reused code with 400', async () => {
		const code = approve();
		await call(POST, { body: { code, code_verifier: verifier } });

		const result = await call(POST, { body: { code, code_verifier: verifier } });

		expect(result.status).toBe(400);
		expect(getAccessTokens({ db, userId: alice.id })).toHaveLength(1);
	});

	it('answers an expired code with 400', async () => {
		vi.useFakeTimers({ toFake: ['Date'] });
		const code = approve();
		vi.advanceTimersByTime(CODE_TTL_MS);

		const result = await call(POST, { body: { code, code_verifier: verifier } });

		expect(result.status).toBe(400);
	});

	it('answers a missing field with 400', async () => {
		expect((await call(POST, { body: { code: approve() } })).status).toBe(400);
	});
});

describe('DELETE /api/cli/token', () => {
	it('revokes the presenting Access Token only', async () => {
		const scope = { db, userId: alice.id };
		const presenting = issueAccessToken(scope, 'laptop');
		const other = issueAccessToken(scope, 'desktop');

		const result = await call(DELETE, {
			user: alice,
			accessTokenId: presenting.accessToken.id
		});

		expect(result.status).toBe(204);
		expect(validateAccessToken(db, presenting.token)).toBeNull();
		expect(validateAccessToken(db, other.token)).not.toBeNull();
	});

	it('answers a request without an Access Token with 401', async () => {
		const token = issueAccessToken({ db, userId: alice.id }, 'laptop');

		const result = await call(DELETE, { user: alice });

		expect(result.status).toBe(401);
		expect(validateAccessToken(db, token.token)).not.toBeNull();
	});
});
