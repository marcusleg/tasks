import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { cli, type Tasks } from './cli';
import { addTask, createList, saved, sidebar } from './lists-tasks';

interface TaskJson {
	id: string;
	shortId: string;
	title: string;
	parentTitle?: string | null;
	subtasks?: TaskJson[];
}

interface ListTasksJson {
	list: { id: string; name: string; shortId: string };
	tasks: TaskJson[];
}

/** Runs `tasks …args --json`, expects it to succeed, and parses what it printed. */
async function json<T>(tasks: Tasks, ...args: string[]): Promise<T> {
	const result = await tasks(...args, '--json');
	expect(result.code, result.stderr).toBe(0);
	return JSON.parse(result.stdout) as T;
}

/** Today on this machine, which is the CLI's: it reads dates in the machine's zone. */
function today(): string {
	const now = new Date();
	const pad = (n: number) => String(n).padStart(2, '0');
	return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

async function setPriority(page: Page, title: string, priority: string) {
	const row = page.locator('li[data-task-id]', {
		has: page.getByRole('button', { name: title, exact: true })
	});
	await row.getByRole('button', { name: 'Priority: None' }).click();
	await saved(page, () => row.getByRole('button', { name: priority, exact: true }).click());
}

test('Tasks made in the app appear in show, priority and agenda', async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 800 });
	const tasks = await cli(page);
	await page.goto('/');
	await addTask(page, 'Plan party');
	await addTask(page, 'Buy milk');
	await setPriority(page, 'Buy milk', 'High');

	const shown = await json<{ lists: ListTasksJson[] }>(tasks, 'show');
	expect(shown.lists.map((list) => list.list.name)).toEqual(['My Tasks']);
	const [milk, party] = shown.lists[0].tasks;
	expect([milk.title, party.title]).toEqual(['Buy milk', 'Plan party']);
	for (const task of [milk, party]) {
		expect(task.shortId.length).toBeGreaterThanOrEqual(4);
		expect(task.id.startsWith(task.shortId)).toBe(true);
	}

	// What the detail panel sends for a Planned Date of today.
	const planned = await page.request.patch(`/api/tasks/${party.id}`, {
		data: { planned: { kind: 'date', date: today() } }
	});
	expect(planned.ok()).toBe(true);

	const one = await json<{ task: TaskJson }>(tasks, 'show', party.shortId);
	expect(one.task).toMatchObject({ id: party.id, title: 'Plan party', parentTitle: null });

	const priority = await json<{ groups: { priority: string; tasks: TaskJson[] }[] }>(
		tasks,
		'priority'
	);
	expect(priority.groups.map((group) => [group.priority, group.tasks.map((t) => t.id)])).toEqual([
		['high', [milk.id]],
		['medium', []],
		['low', []]
	]);

	const agenda = await json<{ overdue: TaskJson[]; days: { date: string; tasks: TaskJson[] }[] }>(
		tasks,
		'agenda'
	);
	expect(agenda.overdue).toEqual([]);
	expect(agenda.days.map((day) => [day.date, day.tasks.map((t) => t.id)])).toEqual([
		[today(), [party.id]]
	]);
});

test('tasks show includes a Hidden List’s Tasks', async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 800 });
	const tasks = await cli(page);
	await page.goto('/');
	await createList(page, 'Secret');
	await addTask(page, 'Surprise');
	await saved(page, () => sidebar(page).getByRole('checkbox', { name: 'Show Secret' }).uncheck());

	const all = await json<{ lists: ListTasksJson[] }>(tasks, 'show');
	const secret = all.lists.find((list) => list.list.name === 'Secret');
	expect(secret?.tasks.map((task) => task.title)).toEqual(['Surprise']);

	const named = await json<{ lists: ListTasksJson[] }>(tasks, 'show', 'secret');
	expect(named.lists.map((list) => list.list.name)).toEqual(['Secret']);
});

test('an ambiguous List name exits 1 and lists the candidates', async ({ page }) => {
	const tasks = await cli(page);
	for (const name of ['Work', 'work']) {
		expect((await page.request.post('/api/lists', { data: { name } })).ok()).toBe(true);
	}

	const result = await tasks('show', 'WORK', '--json');

	expect(result.code).toBe(1);
	expect(result.stdout).toBe('');
	const { error } = JSON.parse(result.stderr) as {
		error: { code: string; candidates: { id: string; shortId: string; name: string }[] };
	};
	expect(error.code).toBe('ambiguous');
	expect(error.candidates.map((candidate) => candidate.name)).toEqual(['Work', 'work']);
	for (const candidate of error.candidates) {
		expect(candidate.id.startsWith(candidate.shortId)).toBe(true);
	}
});
