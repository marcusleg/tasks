/**
 * The Agenda (CONTEXT.md → Agenda): the open Tasks and Subtasks whose Planned Date or Due Date
 * falls in a range of days, grouped by day, with overdue Tasks first.
 *
 * - A Task appears once: under its Planned Date if that falls in the range, otherwise under its
 *   Due Date. Days are the viewer's, so a timed date counts on the day it falls on in their zone.
 * - Overdue Tasks (their Due Date has passed) come first, in a group of their own, and only when
 *   the range starts today or earlier; there they appear whatever their dates, and nowhere else.
 * - Only the current Occurrence of a recurring Task exists, so it is the only one that appears:
 *   nothing is projected from the Recurrence.
 */
import { Temporal } from 'temporal-polyfill';
import { compareTaskDates, isOverdue, today, viewerDate, type Viewer } from './date-display';
import { parseDueDate, parsePlannedDate, type TaskDate } from './dates';
import type { SerializedTask } from './tasks';
import { comparePositions } from './lists';

/** How many days after today the default range ends: today and the next 7 days. */
export const AGENDA_DEFAULT_DAYS = 7;

export interface AgendaRange {
	/** The first day, inclusive. */
	from: Temporal.PlainDate;
	/** The last day, inclusive. */
	to: Temporal.PlainDate;
}

export interface AgendaDay<T> {
	date: Temporal.PlainDate;
	/** In order of the date they're placed by (all day first, then by time), then by Title. */
	tasks: T[];
}

export interface Agenda<T> {
	/** Open Tasks whose Due Date has passed, earliest first. Empty when the range starts later. */
	overdue: T[];
	/** The days of the range that have Tasks, in order. */
	days: AgendaDay<T>[];
}

type AgendaTask = Pick<
	SerializedTask,
	'id' | 'title' | 'planned' | 'due' | 'completedAt' | 'parentId'
>;

/**
 * The range from `from` to `to`, by default the viewer's today and the next
 * {@link AGENDA_DEFAULT_DAYS} days: `from` defaults to today, `to` to `from` + 7 days.
 */
export function agendaRange(
	viewer: Pick<Viewer, 'now' | 'timeZone'>,
	from: Temporal.PlainDate = today(viewer),
	to: Temporal.PlainDate = from.add({ days: AGENDA_DEFAULT_DAYS })
): AgendaRange {
	return { from, to };
}

/**
 * The Agenda of `tasks` (any of the User's Tasks; Completed ones are left out) over `range`, for
 * `viewer`. Titles break ties the way `viewer.locale` sorts them.
 */
export function agenda<T extends AgendaTask>(
	tasks: Iterable<T>,
	range: AgendaRange,
	viewer: Viewer
): Agenda<T> {
	const showOverdue = Temporal.PlainDate.compare(range.from, today(viewer)) <= 0;
	const inRange = (value: TaskDate): Temporal.PlainDate | null => {
		if (value.kind === 'unset') return null;
		const day = viewerDate(value, viewer.timeZone);
		return Temporal.PlainDate.compare(day, range.from) >= 0 &&
			Temporal.PlainDate.compare(day, range.to) <= 0
			? day
			: null;
	};

	const overdue: Placed<T>[] = [];
	const byDay = new Map<string, Placed<T>[]>();
	for (const task of tasks) {
		if (task.completedAt !== null) continue;
		const planned = parsePlannedDate(task.planned);
		const due = parseDueDate(task.due);
		if (showOverdue && isOverdue(due, viewer)) {
			overdue.push({ task, by: due });
			continue;
		}
		const plannedDay = inRange(planned);
		const day = plannedDay ?? inRange(due);
		if (day === null) continue;
		const placed = { task, by: plannedDay ? planned : due };
		const key = day.toString();
		byDay.set(key, [...(byDay.get(key) ?? []), placed]);
	}

	const order = (items: Placed<T>[]) =>
		items
			.sort(
				(a, b) =>
					compareTaskDates(a.by, b.by, viewer.timeZone) ||
					a.task.title.localeCompare(b.task.title, viewer.locale, { sensitivity: 'base' }) ||
					comparePositions(a.task.id, b.task.id)
			)
			.map(({ task }) => task);

	return {
		overdue: order(overdue),
		days: [...byDay.entries()]
			.sort(([a], [b]) => comparePositions(a, b))
			.map(([date, items]) => ({ date: Temporal.PlainDate.from(date), tasks: order(items) }))
	};
}

/** A Task with the date it's placed by. */
interface Placed<T> {
	task: T;
	by: TaskDate;
}
