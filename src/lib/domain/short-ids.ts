/**
 * Short ids (ADR 0007): what the CLI shows next to each List and Task so a User never types a
 * UUID. A short id is the shortest prefix of at least {@link MIN_SHORT_ID_LENGTH} characters that
 * no other id among the same set (the User's Lists, or all of the User's Tasks) starts with.
 */

export const MIN_SHORT_ID_LENGTH = 4;

/** The short id of each of `ids`, keyed by id. Ids are compared by code unit. */
export function shortIds(ids: readonly string[]): Map<string, string> {
	const sorted = [...new Set(ids)].sort();
	const result = new Map<string, string>();
	sorted.forEach((id, i) => {
		// Among sorted ids, the longest prefix shared with any other is shared with a neighbour.
		const shared = Math.max(
			commonPrefixLength(id, sorted[i - 1]),
			commonPrefixLength(id, sorted[i + 1])
		);
		result.set(id, id.slice(0, Math.max(MIN_SHORT_ID_LENGTH, shared + 1)));
	});
	return result;
}

function commonPrefixLength(a: string, b: string | undefined): number {
	if (b === undefined) return 0;
	let length = 0;
	while (length < a.length && length < b.length && a[length] === b[length]) length++;
	return length;
}
