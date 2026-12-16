import { describe, expect, it } from 'vitest';
import { Temporal } from 'temporal-polyfill';
import { agenda, agendaRange, type AgendaRange } from './agenda';
import {
	dateOnly,
	serializeDueDate,
	serializePlannedDate,
	timedDueDate,
	timedPlannedDate,
	unsetDate
} from './dates';
import { serializeTask, type SerializedTask, type Task } from './tasks';
import type { Viewer } from './date-display';

function task(title: string, extra: Partial<SerializedTask> = {}): SerializedTask {
	const base = {
		id: title,
		listId: 'l',
		parentId: null,
		title,
		description: '',
		position: 'a',
		planned: unsetDate,
		due: unsetDate,
		priority: null,
		completedAt: null,
		completedByCascade: false,
		recurrence: null,
		seriesId: null,
		occurrencesSoFar: 1,
		generatedFromTaskId: null,
		changedSinceGenerated: false,
		seriesTemplate: null,
		createdAt: new Date(0),
		updatedAt: new Date(0)
	} as Task;
	return { ...serializeTask(base), ...extra };
}

const planned = (day: string) => serializePlannedDate(dateOnly(day));
const due = (day: string) => serializeDueDate(dateOnly(day));

// Wednesday 9 December 2026, 10:00 in Berlin.
const viewer: Viewer = {
	now: Temporal.Instant.from('2026-12-09T09:00:00Z'),
	timeZone: 'Europe/Berlin'
};
const range = (from: string, to: string): AgendaRange => ({
	from: Temporal.PlainDate.from(from),
	to: Temporal.PlainDate.from(to)
});
const thisWeek = range('2026-12-09', '2026-12-16');

/** The Agenda as `[day, titles]` pairs, Overdue first as `overdue`. */
function shape(tasks: SerializedTask[], over = thisWeek, who = viewer) {
	const result = agenda(tasks, over, who);
	return [
		...(result.overdue.length ? [['overdue', result.overdue.map((t) => t.title)]] : []),
		...result.days.map((day) => [day.date.toString(), day.tasks.map((t) => t.title)])
	];
}

describe('agendaRange', () => {
	// Already Thursday in Berlin, still Wednesday in UTC.
	const lateEvening = {
		now: Temporal.Instant.from('2026-12-09T23:30:00Z'),
		timeZone: 'Europe/Berlin'
	};
	const days = ({ from, to }: AgendaRange) => [from.toString(), to.toString()];

	it('is by default the viewer’s today and the next 7 days', () => {
		expect(days(agendaRange(lateEvening))).toEqual(['2026-12-10', '2026-12-17']);
	});

	it('ends 7 days after a given start', () => {
		const from = Temporal.PlainDate.from('2027-01-30');
		expect(days(agendaRange(lateEvening, from))).toEqual(['2027-01-30', '2027-02-06']);
	});
});

describe('agenda', () => {
	it('groups Tasks by day, leaving out undated, Completed and out-of-range ones', () => {
		expect(
			shape([
				task('Friday', { planned: planned('2026-12-11') }),
				task('Today', { due: due('2026-12-09') }),
				task('Undated'),
				task('Done', { planned: planned('2026-12-10'), completedAt: '2026-12-08T10:00:00.000Z' }),
				task('Next month', { planned: planned('2027-01-11') }),
				task('Last day', { planned: planned('2026-12-16') })
			])
		).toEqual([
			['2026-12-09', ['Today']],
			['2026-12-11', ['Friday']],
			['2026-12-16', ['Last day']]
		]);
	});

	it('places a Task once: under its Planned Date if in range, otherwise its Due Date', () => {
		expect(
			shape([
				task('Both in range', { planned: planned('2026-12-10'), due: due('2026-12-12') }),
				task('Planned before', { planned: planned('2026-12-01'), due: due('2026-12-12') }),
				task('Planned after', { planned: planned('2027-01-05'), due: due('2026-12-14') })
			])
		).toEqual([
			['2026-12-10', ['Both in range']],
			['2026-12-12', ['Planned before']],
			['2026-12-14', ['Planned after']]
		]);
	});

	it('puts overdue Tasks first and only there, whatever their Planned Date', () => {
		expect(
			shape([
				task('Tomorrow', { planned: planned('2026-12-10') }),
				task('Late, planned today', { planned: planned('2026-12-09'), due: due('2026-12-08') }),
				task('Long overdue', { due: due('2026-11-01') }),
				// Due today at 09:00 in Berlin: an hour ago.
				task('This morning', {
					due: serializeDueDate(timedDueDate('2026-12-09T09:00', 'Europe/Berlin'))
				}),
				// Due today at noon: not yet.
				task('Noon', { due: serializeDueDate(timedDueDate('2026-12-09T12:00', 'Europe/Berlin')) })
			])
		).toEqual([
			['overdue', ['Long overdue', 'Late, planned today', 'This morning']],
			['2026-12-09', ['Noon']],
			['2026-12-10', ['Tomorrow']]
		]);
	});

	it('shows Overdue only when the range starts today or earlier', () => {
		const tasks = [
			task('Overdue', { due: due('2026-12-01') }),
			task('Next week', { planned: planned('2026-12-15') })
		];
		expect(shape(tasks, range('2026-12-10', '2026-12-20'))).toEqual([
			['2026-12-15', ['Next week']]
		]);
		expect(shape(tasks, range('2026-11-30', '2026-12-20'))).toEqual([
			['overdue', ['Overdue']],
			['2026-12-15', ['Next week']]
		]);
	});

	it('counts timed dates on the viewer’s day, all-day first, then by time, then Title', () => {
		const at = (dateTime: string, zone = 'Europe/Berlin') =>
			serializePlannedDate(timedPlannedDate(dateTime, zone));
		expect(
			shape([
				task('B at nine', { planned: at('2026-12-10T09:00') }),
				task('Late in New York', { planned: at('2026-12-09T20:00', 'America/New_York') }),
				task('All day', { planned: planned('2026-12-10') }),
				task('A at nine', { planned: at('2026-12-10T09:00') }),
				task('Eight', { planned: at('2026-12-10T08:00') })
			])
		).toEqual([['2026-12-10', ['All day', 'Late in New York', 'Eight', 'A at nine', 'B at nine']]]);
	});

	it('includes Subtasks like any Task', () => {
		const result = agenda(
			[
				task('Parent', { id: 'p' }),
				task('Child', { id: 'c', parentId: 'p', planned: planned('2026-12-10') })
			],
			thisWeek,
			viewer
		);
		expect(result.days.map((day) => day.tasks.map((t) => [t.title, t.parentId]))).toEqual([
			[['Child', 'p']]
		]);
	});

	it('shows only the current Occurrence of a recurring Task, nothing projected', () => {
		const daily = task('Daily', {
			planned: planned('2026-12-10'),
			recurrence: { frequency: 'daily', interval: 1, end: { kind: 'never' }, anchor: 'schedule' },
			seriesId: 's'
		});
		expect(shape([daily])).toEqual([['2026-12-10', ['Daily']]]);
	});

	it('sorts Titles the way the viewer’s locale does', () => {
		const tasks = ['Zebra', 'Äpfel', 'Birne'].map((title) =>
			task(title, { planned: planned('2026-12-10') })
		);
		expect(shape(tasks, thisWeek, { ...viewer, locale: 'de' })).toEqual([
			['2026-12-10', ['Äpfel', 'Birne', 'Zebra']]
		]);
	});
});
