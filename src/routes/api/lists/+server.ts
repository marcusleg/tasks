import { json } from '@sveltejs/kit';
import { serializeList } from '#lib/domain/lists.js';
import { shortIds } from '#lib/domain/short-ids.js';
import { optionalString, readJson, requiredString, withInputErrors } from '#lib/server/http.js';
import { createList, getListSummaries } from '#lib/server/lists.js';
import { userScope } from '#lib/server/scope.js';
import type { RequestHandler } from './$types';

/**
 * The User's Lists in List order, for the CLI (ADR 0007): `{ lists }`, each a List with its
 * `shortId`, `openCount` and `totalCount` (Subtasks included in both counts).
 */
export const GET: RequestHandler = ({ locals }) => {
	const summaries = getListSummaries(userScope(locals));
	const short = shortIds(summaries.map(({ list }) => list.id));
	return json({
		lists: summaries.map(({ list, openCount, totalCount }) => ({
			...serializeList(list),
			shortId: short.get(list.id),
			openCount,
			totalCount
		}))
	});
};

/** Creates a List at the end: `{ id?, name }` → `{ list }`. */
export const POST: RequestHandler = async ({ locals, request }) => {
	const scope = userScope(locals);
	const body = await readJson(request);
	const input = { id: optionalString(body, 'id'), name: requiredString(body, 'name') };

	const list = withInputErrors(() => createList(scope, input));
	return json({ list: serializeList(list) }, { status: 201 });
};
