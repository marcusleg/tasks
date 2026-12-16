import { error, json } from '@sveltejs/kit';
import { Temporal } from 'temporal-polyfill';
import { agendaRange } from '#lib/domain/agenda.js';
import { queryDate, queryTimeZone } from '#lib/server/query.js';
import { readAgenda } from '#lib/server/reads.js';
import { userScope } from '#lib/server/scope.js';
import type { RequestHandler } from './$types';

/**
 * The Agenda (CONTEXT.md → Agenda), for the CLI: `?from&to&timeZone=` → `{ from, to, overdue,
 * days }`. `from` and `to` are days (`YYYY-MM-DD`, both inclusive) in the viewer's `timeZone`; they
 * default to today and `from` + 7 days. `overdue` is there only when the range starts today or
 * earlier (empty otherwise); `days` are the days that have Tasks, each `{ date, tasks }`. Every Task
 * carries its `shortId`, and `parentTitle` for a Subtask (`null` otherwise).
 */
export const GET: RequestHandler = ({ locals, url }) => {
	const timeZone = queryTimeZone(url);
	// From `Date`, like the other routes' `new Date()`, so tests can set the clock.
	const now = Temporal.Instant.fromEpochMilliseconds(Date.now());
	const range = agendaRange({ now, timeZone }, queryDate(url, 'from'), queryDate(url, 'to'));
	if (Temporal.PlainDate.compare(range.from, range.to) > 0) {
		error(400, { message: 'from is after to', code: 'agenda_from_after_to' });
	}
	return json(readAgenda(userScope(locals), range, { now, timeZone, locale: locals.dateLocale }));
};
