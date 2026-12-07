import { describe, expect, it } from 'vitest';
import { InvalidInputError } from '#lib/domain/validation.js';
import { accessTokens } from '#lib/server/db/schema.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';
import { validateAccessToken } from './access-tokens';
import {
	AuthorizationCodes,
	CODE_TTL_MS,
	InvalidCodeError,
	callbackUrl,
	codeChallengeFor,
	parseAuthorizeRequest
} from './cli-authorization';

const verifier = 'v'.repeat(43) + '-._~';
const query = (params: Record<string, string>) => (key: string) => params[key] ?? null;
const valid = {
	port: '53682',
	state: 'xyz',
	code_challenge: codeChallengeFor(verifier),
	name: 'alice@laptop'
};

describe('parseAuthorizeRequest', () => {
	it('reads the CLI’s request', () => {
		expect(parseAuthorizeRequest(query(valid))).toEqual({
			port: 53682,
			state: 'xyz',
			codeChallenge: codeChallengeFor(verifier),
			name: 'alice@laptop'
		});
	});

	it.each([
		['port', ''],
		['port', '0'],
		['port', '65536'],
		['port', '80.5'],
		['port', 'evil.example:80'],
		['state', ''],
		['state', 'x'.repeat(513)],
		['code_challenge', 'short'],
		['code_challenge', '+'.repeat(43)],
		['name', '  '],
		['name', 'x'.repeat(101)]
	])('rejects %s=%j', (key, value) => {
		expect(() => parseAuthorizeRequest(query({ ...valid, [key]: value }))).toThrow(
			InvalidInputError
		);
	});
});

describe('callbackUrl', () => {
	it('only ever points at 127.0.0.1', () => {
		const request = { port: 53682, state: 'a b&c' };
		expect(callbackUrl(request, { code: 'abc' })).toBe(
			'http://127.0.0.1:53682/callback?code=abc&state=a+b%26c'
		);
		expect(callbackUrl(request, { error: 'access_denied' })).toBe(
			'http://127.0.0.1:53682/callback?error=access_denied&state=a+b%26c'
		);
	});
});

describe('AuthorizationCodes', () => {
	const setUp = () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');
		const codes = new AuthorizationCodes();
		const request = parseAuthorizeRequest(query(valid));
		return { db, alice, codes, code: codes.create(alice.id, request) };
	};

	it('exchanges a code and the right verifier for the User’s Access Token', () => {
		const { db, alice, codes, code } = setUp();

		const token = codes.exchange(db, code, verifier);

		expect(validateAccessToken(db, token)?.user.id).toBe(alice.id);
	});

	it('refuses the wrong verifier, and the code is gone afterwards', () => {
		const { db, codes, code } = setUp();

		expect(() => codes.exchange(db, code, 'w'.repeat(43))).toThrow(InvalidCodeError);
		expect(() => codes.exchange(db, code, verifier)).toThrow(InvalidCodeError);
	});

	it('refuses a code used before', () => {
		const { db, codes, code } = setUp();
		codes.exchange(db, code, verifier);

		expect(() => codes.exchange(db, code, verifier)).toThrow(InvalidCodeError);
	});

	it('refuses an unknown code', () => {
		const { db, codes } = setUp();

		expect(() => codes.exchange(db, 'nope', verifier)).toThrow(InvalidCodeError);
	});

	it('refuses an expired code', () => {
		const db = createTestDb();
		const alice = insertUser(db, 'alice');
		const codes = new AuthorizationCodes();
		const issued = new Date('2026-12-07T12:00:00Z');
		const request = parseAuthorizeRequest(query(valid));
		const fresh = codes.create(alice.id, request, issued);
		const stale = codes.create(alice.id, request, issued);
		const justInTime = new Date(issued.getTime() + CODE_TTL_MS - 1);

		expect(codes.exchange(db, fresh, verifier, justInTime)).toMatch(/^tasks_/);
		expect(() =>
			codes.exchange(db, stale, verifier, new Date(issued.getTime() + CODE_TTL_MS))
		).toThrow(InvalidCodeError);
	});

	it('names the Access Token as the CLI asked', () => {
		const { db, codes, code } = setUp();

		codes.exchange(db, code, verifier);

		expect(db.select({ name: accessTokens.name }).from(accessTokens).all()).toEqual([
			{ name: 'alice@laptop' }
		]);
	});
});
