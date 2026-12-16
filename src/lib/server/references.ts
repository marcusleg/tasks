/**
 * References (ADR 0007): how the `[id]` routes under `/api/lists` and `/api/tasks` find what they
 * act on. The browser sends full ids; the CLI also sends a unique prefix of at least
 * {@link MIN_SHORT_ID_LENGTH} characters (the `shortId` every read shows), and for a List its name,
 * compared without case. A reference that matches nothing is a 404 with the route's own code; one
 * that matches several is a 400 `{ message, code: 'ambiguous', candidates }`.
 */
import { error } from '@sveltejs/kit';
import { and, asc, eq } from 'drizzle-orm';
import { MIN_SHORT_ID_LENGTH, shortIds } from '#lib/domain/short-ids.js';
import type { ApiErrorCode } from '#lib/domain/error-codes.js';
import { lists, tasks } from './db/schema.js';
import { notFound } from './http.js';
import { ownedBy, type UserScope } from './scope.js';

/** One of the things an ambiguous reference could mean. */
export type Candidate = { id: string; shortId: string } & ({ title: string } | { name: string });

/** The short id of each of the User's Tasks, Completed included, keyed by id. */
export function taskShortIds(scope: UserScope): Map<string, string> {
	return shortIds(taskRows(scope).map((row) => row.id));
}

/** The short id of each of the User's Lists, keyed by id. */
export function listShortIds(scope: UserScope): Map<string, string> {
	return shortIds(listRows(scope).map((row) => row.id));
}

function taskRows(scope: UserScope) {
	return scope.db
		.select({ id: tasks.id, title: tasks.title })
		.from(tasks)
		.where(ownedBy(tasks.userId, scope))
		.orderBy(asc(tasks.id))
		.all();
}

function listRows(scope: UserScope) {
	return scope.db
		.select({ id: lists.id, name: lists.name })
		.from(lists)
		.where(ownedBy(lists.userId, scope))
		.orderBy(asc(lists.position), asc(lists.id))
		.all();
}

const isPrefixOf = (ref: string) => {
	const prefix = ref.toLowerCase();
	return (id: string) => prefix.length >= MIN_SHORT_ID_LENGTH && id.startsWith(prefix);
};

/** The id of the User's Task that `ref` refers to: its full id or a unique prefix. */
export function resolveTask(
	scope: UserScope,
	ref: string,
	notFoundCode: ApiErrorCode = 'task_not_found'
): string {
	if (hasRow(scope, tasks, ref)) return ref;
	const rows = taskRows(scope);
	return oneMatch(
		ref,
		rows,
		rows.filter((row) => isPrefixOf(ref)(row.id)),
		(row) => ({ title: row.title }),
		() => notFound('Task', notFoundCode)
	);
}

/** The id of the User's List that `ref` refers to: its full id, a unique prefix, or its name. */
export function resolveList(
	scope: UserScope,
	ref: string,
	notFoundCode: ApiErrorCode = 'list_not_found'
): string {
	if (hasRow(scope, lists, ref)) return ref;
	const rows = listRows(scope);
	const name = ref.trim().toLowerCase();
	return oneMatch(
		ref,
		rows,
		rows.filter((row) => row.name.toLowerCase() === name || isPrefixOf(ref)(row.id)),
		(row) => ({ name: row.name }),
		() => notFound('List', notFoundCode)
	);
}

/** Whether the User has a row with the id `ref`: the browser's case, answered without a scan. */
function hasRow(scope: UserScope, table: typeof tasks | typeof lists, ref: string): boolean {
	return (
		scope.db
			.select({ id: table.id })
			.from(table)
			.where(and(eq(table.id, ref), ownedBy(table.userId, scope)))
			.get() !== undefined
	);
}

/** The one row of `matches`; a 404 (`none`) for none, an ambiguous answer for several. */
function oneMatch<R extends { id: string }>(
	ref: string,
	all: R[],
	matches: R[],
	label: (row: R) => { title: string } | { name: string },
	none: () => never
): string {
	if (matches.length === 1) return matches[0].id;
	if (matches.length === 0) none();
	const short = shortIds(all.map((row) => row.id));
	const candidates: Candidate[] = matches.map((row) => ({
		id: row.id,
		shortId: short.get(row.id) as string,
		...label(row)
	}));
	error(400, {
		message: `“${ref}” could mean ${candidates.length} things; use a longer id`,
		code: 'ambiguous',
		candidates
	});
}
