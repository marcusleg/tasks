/**
 * Access Tokens (CONTEXT.md → Access Token, ADR 0006): issuing one to the CLI, resolving a bearer
 * token to its User, and revoking. Only the token's SHA-256 hash is stored. The management
 * functions take a {@link UserScope}; only {@link validateAccessToken} is unscoped, as the token
 * is the secret.
 */
import { createHash, randomBytes } from 'node:crypto';
import { and, asc, eq } from 'drizzle-orm';
import { isLanguagePreference, type LanguagePreference } from '#lib/language.js';
import { parseAccessTokenName, type SerializedAccessToken } from '#lib/domain/access-tokens.js';
import type { Db } from './db/client.js';
import {
	accessTokens,
	userPreferences,
	users,
	type AccessTokenRow,
	type User
} from './db/schema.js';
import { ownedBy, type UserScope } from './scope.js';

const PREFIX = 'tasks_';

/** `tasks_` and 32 random bytes (256 bits) as base64url. */
export const ACCESS_TOKEN_PATTERN = /^tasks_[A-Za-z0-9_-]{43}$/;

export function generateAccessToken(): string {
	return PREFIX + randomBytes(32).toString('base64url');
}

/** What is stored for `token`: its SHA-256 hash, hex-encoded. */
export function hashAccessToken(token: string): string {
	return createHash('sha256').update(token).digest('hex');
}

/** The UTC day of `now`, `YYYY-MM-DD`: what `last_used_on` holds. */
function utcDay(now: Date): string {
	return now.toISOString().slice(0, 10);
}

export function serializeAccessToken(row: AccessTokenRow): SerializedAccessToken {
	return {
		id: row.id,
		name: row.name,
		createdAt: row.createdAt.toISOString(),
		lastUsedOn: row.lastUsedOn
	};
}

/**
 * Issues a new Access Token for the scope's User. The returned `token` goes to the CLI once and is
 * never stored. Throws `InvalidInputError` for a bad name.
 */
export function issueAccessToken(
	scope: UserScope,
	name: string,
	now = new Date()
): { token: string; accessToken: AccessTokenRow } {
	const token = generateAccessToken();
	const accessToken = scope.db
		.insert(accessTokens)
		.values({
			userId: scope.userId,
			name: parseAccessTokenName(name),
			tokenHash: hashAccessToken(token),
			createdAt: now
		})
		.returning()
		.get();
	return { token, accessToken };
}

/** The User's Access Tokens, oldest first. */
export function getAccessTokens(scope: UserScope): AccessTokenRow[] {
	return scope.db
		.select()
		.from(accessTokens)
		.where(ownedBy(accessTokens.userId, scope))
		.orderBy(asc(accessTokens.createdAt), asc(accessTokens.id))
		.all();
}

/** Revokes one of the User's Access Tokens. Returns whether anything was revoked. */
export function revokeAccessToken(scope: UserScope, id: string): boolean {
	return (
		scope.db
			.delete(accessTokens)
			.where(and(eq(accessTokens.id, id), ownedBy(accessTokens.userId, scope)))
			.returning({ id: accessTokens.id })
			.all().length > 0
	);
}

export interface ValidatedAccessToken {
	/** The Access Token's id, so the request can revoke the token it came with. */
	accessTokenId: string;
	user: User;
	/** The User's chosen Language, read in the same query as the User; Automatic if none yet. */
	languagePreference: LanguagePreference;
}

/**
 * Resolves a bearer token to its User, or `null` for a malformed, unknown or revoked one. Records
 * the day it was used, writing at most once a day. Looked up by the token's hash, so timing
 * differences in the index lookup reveal nothing useful about valid tokens.
 */
export function validateAccessToken(
	db: Db,
	token: string,
	now = new Date()
): ValidatedAccessToken | null {
	if (!ACCESS_TOKEN_PATTERN.test(token)) return null;

	const row = db
		.select({
			id: accessTokens.id,
			lastUsedOn: accessTokens.lastUsedOn,
			user: users,
			languagePreference: userPreferences.languagePreference
		})
		.from(accessTokens)
		.innerJoin(users, eq(users.id, accessTokens.userId))
		.leftJoin(userPreferences, eq(userPreferences.userId, users.id))
		.where(eq(accessTokens.tokenHash, hashAccessToken(token)))
		.get();
	if (!row) return null;

	const today = utcDay(now);
	if (row.lastUsedOn !== today) {
		db.update(accessTokens).set({ lastUsedOn: today }).where(eq(accessTokens.id, row.id)).run();
	}

	return {
		accessTokenId: row.id,
		user: row.user,
		languagePreference: isLanguagePreference(row.languagePreference)
			? row.languagePreference
			: 'automatic'
	};
}
