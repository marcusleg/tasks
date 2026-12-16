import type { Locator, Page } from '@playwright/test';
import { Temporal } from 'temporal-polyfill';
import { expect, test } from './fixtures';
import { cli, type Tasks } from './cli';
import { column, detailPanel } from './lists-tasks';

// The CLI reads its dates with --tz in the zone the browser shows them in.
const zone = 'Europe/Berlin';
test.use({ timezoneId: zone, locale: 'en-GB' });

interface TaskJson {
	id: string;
	title: string;
	planned: object | null;
	due: object | null;
	recurrence: object | null;
}

interface Changes {
	upserted: TaskJson[];
}

interface AgendaJson {
	from: string;
	to: string;
	days: { date: string; tasks: TaskJson[] }[];
}

/** Runs `tasks …args --tz Europe/Berlin --json`, expects it to succeed, and parses its output. */
async function json<T>(tasks: Tasks, ...args: string[]): Promise<T> {
	const result = await tasks(...args, '--tz', zone, '--json');
	expect(result.code, result.stderr).toBe(0);
	return JSON.parse(result.stdout) as T;
}

/** `tasks add …` and the new Task. */
async function add(tasks: Tasks, ...args: string[]): Promise<TaskJson> {
	const changes = await json<Changes>(tasks, 'add', ...args);
	return changes.upserted[0];
}

const shown = async (tasks: Tasks, id: string) =>
	(await json<{ task: TaskJson }>(tasks, 'show', id)).task;

const today = () => Temporal.Now.plainDateISO(zone);

/** The next `weekday` (1 = Monday) after today, as `mon`…`sun` mean on the command line. */
function next(weekday: number): string {
	const days = (weekday - today().dayOfWeek + 7) % 7 || 7;
	return today().add({ days }).toString();
}

const dateGroup = (page: Page, name: 'Planned date' | 'Due date'): Locator =>
	detailPanel(page).getByRole('group', { name });

async function openTask(page: Page, title: string): Promise<void> {
	await page.goto('/');
	await column(page, 'My Tasks').getByRole('button', { name: title, exact: true }).click();
	await expect(detailPanel(page)).toBeVisible();
}

test('add sets a timed Planned Date with its Duration and a Due Date; edit --due none clears it', async ({
	page
}) => {
	const tasks = await cli(page);
	const tomorrow = today().add({ days: 1 }).toString();
	const friday = next(5);

	const call = await add(
		tasks,
		'Call the bank',
		'--planned',
		'tomorrow 10:00',
		'--duration',
		'1h',
		'--due',
		'fri'
	);

	const dates = {
		planned: { kind: 'timed', dateTime: `${tomorrow}T10:00`, timeZone: zone, durationMinutes: 60 },
		due: { kind: 'date', date: friday }
	};
	expect(call).toMatchObject(dates);
	expect(await shown(tasks, call.id)).toMatchObject(dates);
	await openTask(page, 'Call the bank');
	const planned = dateGroup(page, 'Planned date');
	await expect(planned.getByLabel('Date', { exact: true })).toHaveValue(tomorrow);
	await expect(planned.getByLabel('Time', { exact: true })).toHaveValue('10:00');
	await expect(planned.getByLabel('Duration')).toHaveValue('60');
	await expect(dateGroup(page, 'Due date').getByLabel('Date', { exact: true })).toHaveValue(friday);

	const [edited] = (await json<Changes>(tasks, 'edit', call.id, '--due', 'none')).upserted;
	expect(edited).toMatchObject({ due: null, planned: dates.planned });
	expect((await shown(tasks, call.id)).due).toBeNull();
	await openTask(page, 'Call the bank');
	await expect(dateGroup(page, 'Due date').getByLabel('Date', { exact: true })).toHaveValue('');
});

test('--every 2w --on mon,thu creates a recurring Task; one without a date is refused', async ({
	page
}) => {
	const tasks = await cli(page);

	const standup = await add(tasks, 'Standup', '--due', 'mon', '--every', '2w', '--on', 'mon,thu');

	expect(standup.recurrence).toEqual({
		frequency: 'weekly',
		interval: 2,
		weekdays: [1, 4],
		end: { kind: 'never' },
		anchor: 'schedule'
	});
	await page.goto('/');
	const row = column(page, 'My Tasks').locator('li[data-task-id]', {
		has: page.getByRole('button', { name: 'Standup', exact: true })
	});
	await expect(row.getByRole('img', { name: /^Repeats every 2 weeks/ })).toBeVisible();

	// The server refuses a Recurrence without a date, and creates nothing.
	const plain = await add(tasks, 'Water plants');
	const refused = await tasks('edit', plain.id, '--every', 'week', '--json');
	expect(refused.code).toBe(1);
	expect(JSON.parse(refused.stderr).error.code).toBe('recurrence_needs_date');
	const undated = await tasks('add', 'Standup notes', '--every', 'day', '--json');
	expect(undated.code).toBe(1);
	expect(JSON.parse(undated.stderr).error.code).toBe('recurrence_needs_date');
	const titles = (await json<{ lists: { tasks: TaskJson[] }[] }>(tasks, 'show')).lists.flatMap(
		(list) => list.tasks.map((task) => task.title)
	);
	expect(titles.toSorted()).toEqual(['Standup', 'Water plants']);
});

test('agenda --from --to returns the days of that range', async ({ page }) => {
	const tasks = await cli(page);
	for (const [title, due] of [
		['Before', '+3d'],
		['Inside', '+10d'],
		['Last day', '+2w'],
		['After', '+15d']
	]) {
		await add(tasks, title, '--due', due);
	}

	const agenda = await json<AgendaJson>(tasks, 'agenda', '--from', '+1w', '--to', '+2w');

	const day = (days: number) => today().add({ days }).toString();
	expect(agenda).toMatchObject({ from: day(7), to: day(14) });
	expect(agenda.days.map(({ date, tasks }) => [date, tasks.map((task) => task.title)])).toEqual([
		[day(10), ['Inside']],
		[day(14), ['Last day']]
	]);
	// A range that ends before it starts is refused with a code the CLI translates.
	const reversed = await tasks('agenda', '--from', '+2w', '--to', '+1w', '--json');
	expect(reversed.code).toBe(1);
	expect(JSON.parse(reversed.stderr).error.code).toBe('agenda_from_after_to');
});
