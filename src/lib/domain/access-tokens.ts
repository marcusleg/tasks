/** Access Tokens as shared by server and browser (CONTEXT.md → Access Token, ADR 0006). */
import { requiredText } from './validation';

export const MAX_ACCESS_TOKEN_NAME_LENGTH = 100;

/** A valid Access Token name: trimmed, non-empty. Throws `InvalidInputError`. */
export function parseAccessTokenName(value: unknown): string {
	return requiredText(value, 'Access Token name', MAX_ACCESS_TOKEN_NAME_LENGTH);
}

/** JSON shape of an Access Token, as the settings page shows it. Never carries the token. */
export interface SerializedAccessToken {
	id: string;
	name: string;
	createdAt: string;
	/** The UTC day (`YYYY-MM-DD`) it was last used on, or `null` if never. */
	lastUsedOn: string | null;
}

/** A `YYYY-MM-DD` day as the date locale writes it, e.g. "7 Dec 2026". */
export function formatDay(day: string, dateLocale: string): string {
	return new Date(`${day}T00:00:00Z`).toLocaleDateString(dateLocale, {
		dateStyle: 'medium',
		timeZone: 'UTC'
	});
}
