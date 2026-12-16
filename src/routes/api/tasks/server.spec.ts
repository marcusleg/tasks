import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import { createList } from '#lib/server/lists.js';
import { completeTask, createTask, getListTasks } from '#lib/server/tasks.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';

let db: Db;
vi.mock('#lib/server/db.js', () => ({ getDb: () => db }));

const { POST } = await import('./+server');

let alice: User;

beforeEach(() => {
	db = createTestDb();
	alice = insertUser(db, 'alice');
});

const scope = () => ({ db, userId: alice.id });

function post(body: object) {
	const url = new URL('http://localhost/api/tasks');
	const request = new Request(url, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify(body)
	});
	return POST({ locals: { user: alice }, request, url, params: {} } as unknown as Parameters<
		typeof POST
	>[0]);
}

async function failure(body: object) {
	try {
		await post(body);
	} catch (cause) {
		return cause as { status: number; body: { code?: string } };
	}
	throw new Error('Expected an error');
}

describe('POST /api/tasks errors', () => {
	it('tells a missing List or parent Task from the code', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;

		const noList = await failure({ listId: crypto.randomUUID(), title: 'A' });
		expect([noList.status, noList.body.code]).toEqual([404, 'task_or_list_not_found']);

		const noParent = await failure({ listId, title: 'A', parentId: crypto.randomUUID() });
		expect([noParent.status, noParent.body.code]).toEqual([404, 'task_or_list_not_found']);
	});

	it('gives a Subtask under a Completed parent the code parent_unavailable', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const parent = createTask(scope(), { listId, title: 'Parent' })!.upserted[0];
		completeTask(scope(), parent.id);

		const refused = await failure({ listId, title: 'Child', parentId: parent.id });

		expect([refused.status, refused.body.code]).toEqual([400, 'parent_unavailable']);
	});
});

const weekly = {
	frequency: 'weekly',
	interval: 2,
	weekdays: [1, 4],
	end: { kind: 'count', count: 6 },
	anchor: 'schedule'
};

describe('POST /api/tasks with a Recurrence', () => {
	it('creates a recurring Task, filling in what the rule leaves out', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;

		const response = await post({
			listId,
			title: 'Standup',
			due: { kind: 'date', date: '2026-12-11' },
			recurrence: weekly
		});
		const monthly = await post({
			listId,
			title: 'Rent',
			due: { kind: 'date', date: '2026-12-31' },
			recurrence: { ...weekly, frequency: 'monthly', weekdays: undefined }
		});

		expect(response.status).toBe(201);
		const [task] = (await response.json()).upserted;
		expect(task.recurrence).toEqual(weekly);
		expect(task.seriesId).toMatch(/^[0-9a-f-]{36}$/);
		const [rent] = (await monthly.json()).upserted;
		expect(rent.recurrence).toMatchObject({ frequency: 'monthly', monthDay: 31 });
	});

	it('creates nothing for a Recurrence the Task can’t have', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const parent = createTask(scope(), { listId, title: 'Parent' })!.upserted[0];

		const undated = await failure({ listId, title: 'Standup', recurrence: weekly });
		expect([undated.status, undated.body.code]).toEqual([400, 'recurrence_needs_date']);

		const dated = { due: { kind: 'date', date: '2026-12-11' } };
		await post({ listId, title: 'Weekly parent', ...dated, recurrence: weekly });
		const series = getListTasks(scope(), listId).find((task) => task.title === 'Weekly parent')!;
		const subtask = await failure({
			listId,
			title: 'Child',
			parentId: series.id,
			...dated,
			recurrence: weekly
		});
		expect([subtask.status, subtask.body.code]).toEqual([400, 'recurrence_not_allowed']);

		expect(
			getListTasks(scope(), listId)
				.map((task) => task.title)
				.toSorted()
		).toEqual([parent.title, 'Weekly parent'].toSorted());
	});
});
