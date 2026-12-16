import type { Locator, Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { cli, type Tasks } from './cli';
import { addTask, column, detailPanel, saved } from './lists-tasks';

interface TaskJson {
	id: string;
	title: string;
	description: string;
	listId: string;
	parentId: string | null;
	priority: string | null;
	completedAt: string | null;
	planned: { kind: string; date?: string } | null;
	recurrence: { frequency: string } | null;
}

interface Changes {
	upserted: TaskJson[];
	deleted: string[];
}

interface ListJson {
	id: string;
	name: string;
}

interface ErrorJson {
	error: { code: string; ref?: string };
}

/** Runs `tasks …args --json`, expects it to succeed, and parses what it printed. */
async function json<T>(tasks: Tasks, ...args: string[]): Promise<T> {
	const result = await tasks(...args, '--json');
	expect(result.code, result.stderr).toBe(0);
	return JSON.parse(result.stdout) as T;
}

/** Runs `tasks …args --json`, expects it to fail with exit code 1, and returns its error. */
async function fails(tasks: Tasks, ...args: string[]): Promise<ErrorJson['error']> {
	const result = await tasks(...args, '--json');
	expect(result.code, result.stdout).toBe(1);
	expect(result.stdout).toBe('');
	return (JSON.parse(result.stderr) as ErrorJson).error;
}

const byId = (changes: Changes, id: string) => changes.upserted.find((task) => task.id === id);

/** `tasks add …` and the new Task. */
async function add(tasks: Tasks, ...args: string[]): Promise<TaskJson> {
	const changes = await json<Changes>(tasks, 'add', ...args);
	return changes.upserted[0];
}

test('add, edit, done, reopen, mv and rm Tasks', async ({ page }) => {
	const tasks = await cli(page);
	const { lists } = await json<{ lists: ListJson[] }>(tasks, 'lists');
	const first = lists[0];
	const { list: groceries } = await json<{ list: ListJson }>(tasks, 'lists', 'add', 'Groceries');

	const milk = await add(tasks, 'Buy milk');
	expect(milk).toMatchObject({ title: 'Buy milk', listId: first.id, parentId: null });
	const bread = await add(tasks, 'Bread', '-l', 'groceries', '--description', 'Rye');
	expect(bread).toMatchObject({ listId: groceries.id, description: 'Rye' });
	const oat = await add(tasks, 'Oat milk', '--parent', milk.id.slice(0, 8));
	expect(oat).toMatchObject({ listId: first.id, parentId: milk.id });

	const edited = await json<Changes>(
		tasks,
		'edit',
		milk.id,
		'--title',
		'Buy oat milk',
		'--description',
		'Two cartons',
		'--priority',
		'high'
	);
	expect(byId(edited, milk.id)).toMatchObject({
		title: 'Buy oat milk',
		description: 'Two cartons',
		priority: 'high'
	});

	// Completing the parent completes its Subtask; reopening it reopens that one too.
	const [done] = await json<Changes[]>(tasks, 'done', milk.id);
	expect(byId(done, milk.id)?.completedAt).toBeTruthy();
	expect(byId(done, oat.id)?.completedAt).toBeTruthy();
	const [reopened] = await json<Changes[]>(tasks, 'reopen', milk.id);
	expect(byId(reopened, milk.id)?.completedAt).toBeNull();
	expect(byId(reopened, oat.id)?.completedAt).toBeNull();

	// To another List, with its Subtask; under a parent; out of it again.
	const moved = await json<Changes>(tasks, 'mv', milk.id, '-l', groceries.id.slice(0, 8));
	expect(byId(moved, milk.id)).toMatchObject({ listId: groceries.id, parentId: null });
	expect(byId(moved, oat.id)).toMatchObject({ listId: groceries.id, parentId: milk.id });
	const under = await json<Changes>(tasks, 'mv', bread.id, '--parent', milk.id);
	expect(byId(under, bread.id)).toMatchObject({ listId: groceries.id, parentId: milk.id });
	// Out of its parent: right after it, as the app's outdent does.
	await add(tasks, 'Butter', '-l', 'groceries');
	const top = await json<Changes>(tasks, 'mv', bread.id, '--top');
	expect(byId(top, bread.id)).toMatchObject({ listId: groceries.id, parentId: null });
	const order = await json<{ lists: { tasks: TaskJson[] }[] }>(tasks, 'show', 'Groceries');
	expect(order.lists[0].tasks.map((task) => task.title)).toEqual([
		'Butter',
		'Buy oat milk',
		'Bread'
	]);
	expect(await fails(tasks, 'mv', bread.id, '--top')).toMatchObject({ code: 'not_a_subtask' });

	const [removed] = await json<Changes[]>(tasks, 'rm', milk.id);
	expect(removed.deleted.toSorted()).toEqual([milk.id, oat.id].toSorted());
	const shown = await json<{ lists: { tasks: TaskJson[] }[] }>(tasks, 'show', 'Groceries');
	expect(shown.lists[0].tasks.map((task) => task.title)).toEqual(['Butter', 'Bread']);
});

test('lists add, rename and rm, which refuses a List with Tasks without --force', async ({
	page
}) => {
	const tasks = await cli(page);
	const { list } = await json<{ list: ListJson }>(tasks, 'lists', 'add', 'Errands');
	const renamed = await json<{ list: ListJson }>(tasks, 'lists', 'rename', 'errands', 'Chores');
	expect(renamed.list).toMatchObject({ id: list.id, name: 'Chores' });
	await add(tasks, 'Post a letter', '-l', 'Chores');

	expect(await fails(tasks, 'lists', 'rm', 'Chores')).toMatchObject({ code: 'list_not_empty' });
	const names = async () =>
		(await json<{ lists: ListJson[] }>(tasks, 'lists')).lists.map((l) => l.name);
	expect(await names()).toEqual(['My Tasks', 'Chores']);

	const deleted = await json<{ list: ListJson }>(tasks, 'lists', 'rm', 'Chores', '--force');
	expect(deleted.list.id).toBe(list.id);
	expect(await names()).toEqual(['My Tasks']);

	// An empty List needs no --force.
	await json(tasks, 'lists', 'add', 'Empty');
	await json(tasks, 'lists', 'rm', 'Empty');
	expect(await names()).toEqual(['My Tasks']);
});

test('done a b c with one unknown reference completes the other two and exits 1', async ({
	page
}) => {
	const tasks = await cli(page);
	const a = await add(tasks, 'A');
	const b = await add(tasks, 'B');

	const result = await tasks('done', a.id, 'ffffffff', b.id, '--json');

	expect(result.code).toBe(1);
	const [doneA, unknown, doneB] = JSON.parse(result.stdout) as [Changes, ErrorJson, Changes];
	expect(byId(doneA, a.id)?.completedAt).toBeTruthy();
	expect(unknown.error).toMatchObject({ code: 'task_not_found', ref: 'ffffffff' });
	expect(byId(doneB, b.id)?.completedAt).toBeTruthy();
	for (const task of [a, b]) {
		const shown = await json<{ task: TaskJson }>(tasks, 'show', task.id);
		expect(shown.task.completedAt).toBeTruthy();
	}
});

const openList = (page: Page): Locator =>
	column(page, 'My Tasks').getByRole('list', { name: 'Open tasks' });

/** Makes `title` in the app: planned on Wednesday 10 Mar 2027, weekly. */
async function weeklyTaskInTheApp(page: Page, title: string): Promise<void> {
	await addTask(page, title);
	await openList(page).getByRole('button', { name: title, exact: true }).click();
	const planned = detailPanel(page)
		.getByRole('group', { name: 'Planned date' })
		.getByLabel('Date', { exact: true });
	await saved(page, async () => {
		await planned.fill('2027-03-10');
		await planned.blur();
	});
	await saved(page, () =>
		detailPanel(page).getByRole('combobox', { name: 'Repeat', exact: true }).selectOption('Weekly')
	);
	await page.keyboard.press('Escape');
	await expect(detailPanel(page)).toBeHidden();
}

/** The one open Task of the User's first List. */
async function onlyTask(tasks: Tasks): Promise<TaskJson> {
	const shown = await json<{ lists: { tasks: TaskJson[] }[] }>(tasks, 'show', 'My Tasks');
	expect(shown.lists[0].tasks).toHaveLength(1);
	return shown.lists[0].tasks[0];
}

/** `tasks done` of a recurring Task: the completed one and the next Occurrence. */
async function complete(tasks: Tasks, task: TaskJson): Promise<TaskJson> {
	const [changes] = await json<Changes[]>(tasks, 'done', task.id);
	expect(byId(changes, task.id)?.completedAt).toBeTruthy();
	const next = changes.upserted.find((other) => other.id !== task.id);
	expect(next).toMatchObject({ completedAt: null, recurrence: { frequency: 'weekly' } });
	return next as TaskJson;
}

test('completing a recurring Task made in the app answers its next Occurrence', async ({
	page
}) => {
	await page.setViewportSize({ width: 1280, height: 800 });
	const tasks = await cli(page);
	await page.goto('/');
	await weeklyTaskInTheApp(page, 'Water plants');
	const task = await onlyTask(tasks);

	const next = await complete(tasks, task);

	expect(next).toMatchObject({
		title: 'Water plants',
		planned: { kind: 'date', date: '2027-03-17' }
	});
	expect((await onlyTask(tasks)).id).toBe(next.id);
});

test('edit and rm of a recurring Task need --this or --future', async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 800 });
	const tasks = await cli(page);
	await page.goto('/');
	await weeklyTaskInTheApp(page, 'Water plants');
	const first = await onlyTask(tasks);

	expect(await fails(tasks, 'edit', first.id, '--title', 'Water once')).toMatchObject({
		code: 'scope_required'
	});
	const refused = await tasks('rm', first.id, '--json');
	expect(refused.code).toBe(1);
	expect(JSON.parse(refused.stdout)[0].error.code).toBe('scope_required');
	expect((await onlyTask(tasks)).title).toBe('Water plants');

	// This Occurrence: the next one has the series' Title again.
	await json(tasks, 'edit', first.id, '--title', 'Water once', '--this');
	const second = await complete(tasks, first);
	expect(second.title).toBe('Water plants');

	// This and all future: the next one has the new Title.
	await json(tasks, 'edit', second.id, '--title', 'Water all', '--future');
	const third = await complete(tasks, second);
	expect(third).toMatchObject({ title: 'Water all', planned: { date: '2027-03-24' } });

	// Deleting This Occurrence skips to the next.
	const [skipped] = await json<Changes[]>(tasks, 'rm', third.id, '--this');
	expect(skipped.deleted).toEqual([third.id]);
	const fourth = skipped.upserted.find((task) => task.id !== third.id);
	expect(fourth).toMatchObject({ title: 'Water all', planned: { date: '2027-03-31' } });

	// Deleting this and all future ends the series.
	const [ended] = await json<Changes[]>(tasks, 'rm', (fourth as TaskJson).id, '--future');
	expect(ended).toMatchObject({ upserted: [], deleted: [(fourth as TaskJson).id] });
	const shown = await json<{ lists: { tasks: TaskJson[] }[] }>(tasks, 'show', 'My Tasks');
	expect(shown.lists[0].tasks).toEqual([]);
});
