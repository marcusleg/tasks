import { json } from '@sveltejs/kit';
import { notFound } from '#lib/server/http.js';
import { queryBoolean, queryTimeZone } from '#lib/server/query.js';
import { readListTasks } from '#lib/server/reads.js';
import { resolveList } from '#lib/server/references.js';
import { userScope } from '#lib/server/scope.js';
import type { RequestHandler } from './$types';

/**
 * A List's Tasks, for the CLI (ADR 0007): `?completed=&timeZone=` → `{ list, tasks, completed? }`.
 * `tasks` are the open top-level Tasks in the List's Sort Mode (dated modes by the viewer's
 * `timeZone`), each with its `subtasks`: open ones in the Sort Mode, then Completed ones.
 * `completed=true` adds the Completed top-level Tasks, most recently Completed first. Every Task
 * carries its `shortId`, the List too. The List is a full id, a unique prefix or its name.
 */
export const GET: RequestHandler = ({ locals, params, url }) => {
	const scope = userScope(locals);
	const read = readListTasks(scope, resolveList(scope, params.id), {
		completed: queryBoolean(url, 'completed'),
		timeZone: queryTimeZone(url),
		locale: locals.dateLocale
	});
	if (!read) notFound('List', 'list_not_found');
	return json(read);
};
