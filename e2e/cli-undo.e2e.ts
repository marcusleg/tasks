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

test.beforeEach(async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 800 });
});

/** Runs `tasks …args --json`, expects it to succeed, and parses what it printed. */
async function json<T>(tasks: Tasks, ...args: string[]): Promise<T> {
	const result = await tasks(...args, '--json');
	expect(result.code, result.stderr).toBe(0);
	return JSON.parse(result.stdout) as T;
}

/** Runs `tasks …args --json` and returns its answer's `undo` id. */
async function undoId(tasks: Tasks, ...args: string[]): Promise<string> {
	const { undo } = await json<Changes>(tasks, ...args);
	expect(undo).toEqual(expect.any(String));
	return undo as string;
}

/** Runs `tasks …args --json`, expects it to fail, and returns its error's `code`. */
async function errorCode(tasks: Tasks, ...args: string[]): Promise<string> {
	const result = await tasks(...args, '--json');
	expect(result.code).toBe(1);
	expect(result.stdout).toBe('');
	return (JSON.parse(result.stderr) as { error: { code: string } }).error.code;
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
	expect(await errorCode(tasks, 'undo', removed)).toBe('undo_unavailable');
});

test('done of several Tasks answers each, with its own undo id', async ({ page }) => {
	const tasks = await cli(page);
	const a = (await json<Changes>(tasks, 'add', 'A')).upserted[0];
	const b = (await json<Changes>(tasks, 'add', 'B')).upserted[0];

	const answers = await json<Changes[]>(tasks, 'done', a.id, b.id);

	expect(answers.map((answer) => answer.upserted[0].id)).toEqual([a.id, b.id]);
	expect(answers.every((answer) => typeof answer.undo === 'string')).toBe(true);
	// Only the latest action can be undone.
	expect(await errorCode(tasks, 'undo', answers[0].undo as string)).toBe('undo_unavailable');
	await json<Changes>(tasks, 'undo', answers[1].undo as string);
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

	expect(await errorCode(tasks, 'undo', removed)).toBe('undo_unavailable');
	expect((await tasks('show', milk.id, '--json')).code).toBe(1);
});
