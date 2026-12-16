import { expect, test } from './fixtures';
import { cli, type Tasks } from './cli';
import { addTask, column } from './lists-tasks';

interface TaskJson {
	id: string;
	title: string;
	listId: string;
	completedAt: string | null;
	subtasks: TaskJson[];
}

interface Changes {
	upserted: TaskJson[];
	deleted: string[];
	undo?: string | null;
}

const NOTHING_TO_UNDO = 'Nothing to undo: a later action replaced it, or it was used\n';

test.beforeEach(async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 800 });
});

/** Runs `tasks …args --json`, expects it to succeed, and parses what it printed. */
async function json<T>(tasks: Tasks, ...args: string[]): Promise<T> {
	const result = await tasks(...args, '--json');
	expect(result.code, result.stderr).toBe(0);
	return JSON.parse(result.stdout) as T;
}

/** Runs `tasks …args` for its readable output and returns the id its undo hint names. */
async function undoId(tasks: Tasks, ...args: string[]): Promise<string> {
	const result = await tasks(...args);
	expect(result.code, result.stderr).toBe(0);
	const hint = /\nundo: tasks undo (\S+)\n$/.exec(result.stdout);
	expect(hint, result.stdout).not.toBeNull();
	return (hint as RegExpExecArray)[1];
}

/** Party with the Subtasks Cake and Candles, in the User's first List. */
async function party(tasks: Tasks): Promise<TaskJson> {
	const add = async (...args: string[]) => (await json<Changes>(tasks, 'add', ...args)).upserted[0];
	const parent = await add('Party');
	await add('Cake', '--parent', parent.id);
	await add('Candles', '--parent', parent.id);
	return shown(tasks, parent.id);
}

async function shown(tasks: Tasks, id: string): Promise<TaskJson> {
	return (await json<{ task: TaskJson }>(tasks, 'show', id)).task;
}

/** What Undo has to put back: the Task and its Subtasks, without their order or new fields. */
const state = (task: TaskJson) => ({
	listId: task.listId,
	completedAt: task.completedAt,
	subtasks: task.subtasks.map(({ title, listId, completedAt }) => ({
		title,
		listId,
		completedAt
	}))
});

test('done, rm and mv -l print an undo id, and tasks undo puts the Task back with its Subtasks', async ({
	page
}) => {
	const tasks = await cli(page);
	const before = await party(tasks);
	const { list: groceries } = await json<{ list: { id: string } }>(
		tasks,
		'lists',
		'add',
		'Groceries'
	);

	const done = await undoId(tasks, 'done', before.id);
	const completed = await shown(tasks, before.id);
	expect(completed.completedAt).toBeTruthy();
	expect(completed.subtasks.every((subtask) => subtask.completedAt)).toBe(true);
	await json<Changes>(tasks, 'undo', done);
	expect(state(await shown(tasks, before.id))).toEqual(state(before));

	const moved = await undoId(tasks, 'mv', before.id, '-l', 'Groceries');
	const elsewhere = await shown(tasks, before.id);
	expect(elsewhere.listId).toBe(groceries.id);
	expect(elsewhere.subtasks.map((subtask) => subtask.listId)).toEqual([groceries.id, groceries.id]);
	await json<Changes>(tasks, 'undo', moved);
	expect(state(await shown(tasks, before.id))).toEqual(state(before));

	const removed = await undoId(tasks, 'rm', before.id);
	expect((await tasks('show', before.id, '--json')).code).toBe(1);
	const undone = await json<Changes>(tasks, 'undo', removed);
	expect(undone.upserted).toHaveLength(3);
	expect(state(await shown(tasks, before.id))).toEqual(state(before));

	// Used once: the same id again has nothing to undo.
	const again = await tasks('undo', removed);
	expect(again.code).toBe(1);
	expect(again.stderr).toBe(NOTHING_TO_UNDO);
	expect(again.stdout).toBe('');
});

test('done a b prints no undo hint, and --json has each answer’s undo', async ({ page }) => {
	const tasks = await cli(page);
	const a = (await json<Changes>(tasks, 'add', 'A')).upserted[0];
	const b = (await json<Changes>(tasks, 'add', 'B')).upserted[0];
	const c = (await json<Changes>(tasks, 'add', 'C')).upserted[0];

	const result = await tasks('done', a.id, b.id);
	expect(result.code, result.stderr).toBe(0);
	expect(result.stdout).not.toContain('undo');

	const answers = await json<Changes[]>(tasks, 'done', c.id);
	expect(answers[0].undo).toEqual(expect.any(String));
});

test('an undo id is gone once the browser takes a later undoable action', async ({ page }) => {
	const tasks = await cli(page);
	const milk = (await json<Changes>(tasks, 'add', 'Milk')).upserted[0];
	const removed = await undoId(tasks, 'rm', milk.id);

	await page.goto('/');
	await addTask(page, 'Bread');
	const completed = page.waitForResponse(
		(r) => r.url().endsWith('/complete') && r.request().method() === 'POST'
	);
	await column(page, 'My Tasks')
		.getByRole('list', { name: 'Open tasks' })
		.getByRole('checkbox', { name: 'Bread', exact: true })
		.click();
	expect((await completed).ok()).toBe(true);

	const result = await tasks('undo', removed);
	expect(result.code).toBe(1);
	expect(result.stderr).toBe(NOTHING_TO_UNDO);
	expect((await tasks('show', milk.id, '--json')).code).toBe(1);
});
