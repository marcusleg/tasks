import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { accessTokens, users } from '#lib/server/db/schema.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';
import {
	ACCESS_TOKEN_PATTERN,
	getAccessTokens,
	hashAccessToken,
	issueAccessToken,
	revokeAccessToken,
	validateAccessToken
} from './access-tokens';

const at = (iso: string) => new Date(iso);

describe('Access Tokens', () => {
	it('issues a tasks_ token with 256 random bits and stores only its hash', () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');

		const { token, accessToken } = issueAccessToken({ db, userId: alice.id }, ' alice@laptop ');

		expect(token).toMatch(ACCESS_TOKEN_PATTERN);
		expect(Buffer.from(token.slice('tasks_'.length), 'base64url')).toHaveLength(32);
		const rows = db.select().from(accessTokens).all();
		expect(rows).toEqual([
			expect.objectContaining({
				id: accessToken.id,
				userId: alice.id,
				name: 'alice@laptop',
				tokenHash: hashAccessToken(token),
				lastUsedOn: null
			})
		]);
		expect(rows[0].tokenHash).toMatch(/^[0-9a-f]{64}$/);
		expect(JSON.stringify(rows)).not.toContain(token.slice('tasks_'.length));
	});

	it('resolves a token to its User and Access Token', () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');
		const bob = insertUser(db, 'bob');
		const forAlice = issueAccessToken({ db, userId: alice.id }, 'a');
		const forBob = issueAccessToken({ db, userId: bob.id }, 'b');

		expect(validateAccessToken(db, forAlice.token)).toMatchObject({
			accessTokenId: forAlice.accessToken.id,
			user: { id: alice.id },
			languagePreference: 'automatic'
		});
		expect(validateAccessToken(db, forBob.token)?.user.id).toBe(bob.id);
	});

	it('rejects malformed, unknown and revoked tokens', () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');
		const scope = { db, userId: alice.id };
		const { token, accessToken } = issueAccessToken(scope, 'a');

		expect(validateAccessToken(db, 'nope')).toBeNull();
		expect(validateAccessToken(db, token.slice('tasks_'.length))).toBeNull();
		expect(validateAccessToken(db, `tasks_${'x'.repeat(43)}`)).toBeNull();

		expect(revokeAccessToken(scope, accessToken.id)).toBe(true);
		expect(validateAccessToken(db, token)).toBeNull();
	});

	it('writes the last-used day at most once a day', () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');
		const { token, accessToken } = issueAccessToken({ db, userId: alice.id }, 'a');
		const lastUsedOn = () =>
			db
				.select({ day: accessTokens.lastUsedOn })
				.from(accessTokens)
				.where(eq(accessTokens.id, accessToken.id))
				.get()?.day;
		// Counts the UPDATEs that reach SQLite.
		let writes = 0;
		const client = db.$client;
		const prepare = client.prepare.bind(client);
		client.prepare = ((sql: string) => {
			if (/^update "access_tokens"/i.test(sql)) writes++;
			return prepare(sql);
		}) as typeof client.prepare;

		validateAccessToken(db, token, at('2026-12-07T08:00:00Z'));
		expect(lastUsedOn()).toBe('2026-12-07');
		validateAccessToken(db, token, at('2026-12-07T12:00:00Z'));
		validateAccessToken(db, token, at('2026-12-07T23:59:59Z'));
		expect(writes).toBe(1);

		validateAccessToken(db, token, at('2026-12-08T01:00:00Z'));
		expect(lastUsedOn()).toBe('2026-12-08');
		expect(writes).toBe(2);
	});

	it('lists and revokes only the scope’s own Access Tokens', () => {
		const db = createTestDb();
		const alice = { db, userId: insertUser(db, 'alice').id };
		const bob = { db, userId: insertUser(db, 'bob').id };
		const first = issueAccessToken(alice, 'first', at('2026-12-01T00:00:00Z'));
		const second = issueAccessToken(alice, 'second', at('2026-12-02T00:00:00Z'));
		const bobs = issueAccessToken(bob, 'bob');

		expect(getAccessTokens(alice).map((t) => t.name)).toEqual(['first', 'second']);
		expect(revokeAccessToken(alice, bobs.accessToken.id)).toBe(false);
		expect(validateAccessToken(db, bobs.token)).not.toBeNull();

		expect(revokeAccessToken(alice, first.accessToken.id)).toBe(true);
		expect(getAccessTokens(alice).map((t) => t.id)).toEqual([second.accessToken.id]);
	});

	it('goes with its User', () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');
		issueAccessToken({ db, userId: alice.id }, 'a');

		db.delete(users).where(eq(users.id, alice.id)).run();

		expect(db.select().from(accessTokens).all()).toEqual([]);
	});
});
