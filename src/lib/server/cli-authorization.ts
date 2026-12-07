/**
 * The loopback sign-in of the CLI (ADR 0006): the approval page's request, the single-use codes
 * it hands to the CLI's loopback address, and their exchange for an Access Token with the PKCE
 * verifier. Codes live in memory only: they last minutes, and a restart just means signing in
 * again.
 */
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { parseAccessTokenName } from '#lib/domain/access-tokens.js';
import { InvalidInputError } from '#lib/domain/validation.js';
import { issueAccessToken } from './access-tokens.js';
import type { Db } from './db/client.js';
import { isConstraintError } from './http.js';

/** How long the CLI has to exchange a code. */
export const CODE_TTL_MS = 5 * 60 * 1000;

const MAX_STATE_LENGTH = 512;
/** An S256 challenge: the SHA-256 of the verifier, base64url without padding. */
const CHALLENGE_PATTERN = /^[A-Za-z0-9_-]{43}$/;
/** RFC 7636's verifier: 43 to 128 unreserved characters. */
const VERIFIER_PATTERN = /^[A-Za-z0-9._~-]{43,128}$/;

/** What the CLI asks for on `/cli/authorize`. */
export interface AuthorizeRequest {
	/** The CLI's port on `127.0.0.1`. Only a port is taken, so only loopback redirects exist. */
	port: number;
	state: string;
	codeChallenge: string;
	/** The Access Token's name, e.g. `alice@laptop`. */
	name: string;
}

/**
 * Reads an {@link AuthorizeRequest} from the approval page's query or form fields. Throws
 * `InvalidInputError` when anything is missing or malformed.
 */
export function parseAuthorizeRequest(get: (key: string) => string | null): AuthorizeRequest {
	const portText = get('port') ?? '';
	const port = Number(portText);
	if (!/^\d{1,5}$/.test(portText) || port < 1 || port > 65535) {
		throw new InvalidInputError('port must be a port number');
	}
	const state = get('state') ?? '';
	if (!state || state.length > MAX_STATE_LENGTH) {
		throw new InvalidInputError(`state is required, at most ${MAX_STATE_LENGTH} characters`);
	}
	const codeChallenge = get('code_challenge') ?? '';
	if (!CHALLENGE_PATTERN.test(codeChallenge)) {
		throw new InvalidInputError('code_challenge must be an S256 PKCE challenge');
	}
	return { port, state, codeChallenge, name: parseAccessTokenName(get('name') ?? '') };
}

/** Where the browser goes after the User's choice: the CLI's loopback listener. */
export function callbackUrl(
	request: Pick<AuthorizeRequest, 'port' | 'state'>,
	result: { code: string } | { error: 'access_denied' }
): string {
	const url = new URL(`http://127.0.0.1:${request.port}/callback`);
	if ('code' in result) url.searchParams.set('code', result.code);
	else url.searchParams.set('error', result.error);
	url.searchParams.set('state', request.state);
	return url.href;
}

interface PendingCode {
	userId: string;
	name: string;
	codeChallenge: string;
	expiresAt: number;
}

/** The S256 challenge for a PKCE verifier. */
export function codeChallengeFor(verifier: string): string {
	return createHash('sha256').update(verifier).digest('base64url');
}

/** Thrown when a code can't be exchanged: unknown, used, expired, or the wrong verifier. */
export class InvalidCodeError extends Error {
	constructor() {
		super('Invalid or expired code');
		this.name = 'InvalidCodeError';
	}
}

/** The pending codes of one server process. */
export class AuthorizationCodes {
	readonly #pending = new Map<string, PendingCode>();

	/** A new single-use code for the User's approval of `request`, valid for {@link CODE_TTL_MS}. */
	create(userId: string, request: AuthorizeRequest, now = new Date()): string {
		this.#deleteExpired(now);
		const code = randomBytes(32).toString('base64url');
		this.#pending.set(code, {
			userId,
			name: request.name,
			codeChallenge: request.codeChallenge,
			expiresAt: now.getTime() + CODE_TTL_MS
		});
		return code;
	}

	/**
	 * Exchanges a code and its PKCE verifier for a new Access Token. The code is gone after the
	 * first attempt, whether it succeeds or not. Throws {@link InvalidCodeError}.
	 */
	exchange(db: Db, code: string, verifier: string, now = new Date()): string {
		const pending = this.#pending.get(code);
		this.#pending.delete(code);
		if (!pending || pending.expiresAt <= now.getTime()) throw new InvalidCodeError();
		if (!VERIFIER_PATTERN.test(verifier)) throw new InvalidCodeError();

		const expected = Buffer.from(pending.codeChallenge);
		const actual = Buffer.from(codeChallengeFor(verifier));
		if (actual.length !== expected.length || !timingSafeEqual(actual, expected)) {
			throw new InvalidCodeError();
		}

		try {
			return issueAccessToken({ db, userId: pending.userId }, pending.name, now).token;
		} catch (cause) {
			// The User was deleted after approving.
			if (isConstraintError(cause, 'SQLITE_CONSTRAINT_FOREIGNKEY')) throw new InvalidCodeError();
			throw cause;
		}
	}

	#deleteExpired(now: Date): void {
		for (const [code, pending] of this.#pending) {
			if (pending.expiresAt <= now.getTime()) this.#pending.delete(code);
		}
	}
}

/** This server's pending codes, shared by the approval page and the token endpoint. */
export const authorizationCodes = new AuthorizationCodes();
