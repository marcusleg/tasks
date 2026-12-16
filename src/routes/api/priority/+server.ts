import { json } from '@sveltejs/kit';
import { queryTimeZone } from '#lib/server/query.js';
import { readPriorityView } from '#lib/server/reads.js';
import { userScope } from '#lib/server/scope.js';
import type { RequestHandler } from './$types';

/**
 * The Priority View, for the CLI (ADR 0007): `?timeZone=` → `{ groups }`, one per Priority (High,
 * Medium, Low; empty ones included), each `{ priority, tasks }` in the app's order. Every Task
 * carries its `shortId`, and `parentTitle` for a Subtask (`null` otherwise).
 */
export const GET: RequestHandler = ({ locals, url }) =>
	json(
		readPriorityView(userScope(locals), {
			timeZone: queryTimeZone(url),
			locale: locals.dateLocale
		})
	);
