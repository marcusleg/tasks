import { beforeEach, describe, expect, it, vi } from 'vitest';
import { dateOnly } from '#lib/domain/dates.js';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import { createList, updateList } from '#lib/server/lists.js';
import { completeTask, createTask } from '#lib/server/tasks.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';

let db: Db;
vi.mock('#lib/server/db.js', () => ({ getDb: () => db }));

const { GET } = await import('./+server');

let alice: User;

beforeEach(() => {
	db = createTestDb();
	alice = insertUser(db, 'alice');
});

const scope = () => ({ db, userId: alice.id });

type Read = { id: string; title: string; shortId: string; subtasks?: Read[] };
type Answer = {
	list: { id: string; name: string; shortId: string };
	tasks: Read[];
	completed?: Read[];
};

function get(ref: string, query = '') {
	const url = new URL(`http://localhost/api/lists/${ref}/tasks${query}`);
	return GET({
		locals: { user: alice, dateLocale: 'en' },
		request: new Request(url),
		url,
		params: { id: ref }
	} as unknown as Parameters<typeof GET>[0]);
}

async function failure(ref: string, query = '') {
	try {
		await get(ref, query);
	} catch (cause) {
		return cause as { status: number; body: { code?: string } };
	}
	throw new Error('Expected an error');
}

async function read(ref: string, query = ''): Promise<Answer> {
	const response = await get(ref, query);
	expect(response.status).toBe(200);
	return (await response.json()) as Answer;
}

const titles = (tasks: Read[]): unknown[] =>
	tasks.map((task) => (task.subtasks?.length ? [task.title, titles(task.subtasks)] : task.title));

describe('GET /api/lists/[ref]/tasks', () => {
	it('answers the open Tasks in the List’s Sort Mode, Subtasks nested', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const add = (title: string, extra = {}) =>
			createTask(scope(), { listId, title, ...extra })!.upserted[0];
		const late = add('Late', { planned: dateOnly('2027-03-01') });
		add('Undated');
		const early = add('Early', { planned: dateOnly('2027-01-01') });
		add('Sub late', { parentId: early.id, planned: dateOnly('2027-02-01') });
		add('Sub early', { parentId: early.id, planned: dateOnly('2027-01-15') });
		completeTask(scope(), add('Sub done', { parentId: early.id }).id);
		completeTask(scope(), add('Done').id);
		add('Sub of late', { parentId: late.id });
		updateList(scope(), listId, { sortMode: 'planned' });

		const answer = await read(listId);

		expect(answer.list).toMatchObject({ id: listId, name: 'Chores', shortId: listId.slice(0, 4) });
		// Completed Subtasks of an open parent stay, after the open ones.
		expect(titles(answer.tasks)).toEqual([
			['Early', ['Sub early', 'Sub late', 'Sub done']],
			['Late', ['Sub of late']],
			'Undated'
		]);
		expect(answer.completed).toBeUndefined();
	});

	it('adds the Completed Tasks with completed=true, most recent first', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const add = (title: string, extra = {}) =>
			createTask(scope(), { listId, title, ...extra })!.upserted[0];
		const first = add('First');
		add('Its Subtask', { parentId: first.id });
		const second = add('Second');
		add('Open');
		completeTask(scope(), first.id, new Date('2026-12-01T10:00:00Z'));
		completeTask(scope(), second.id, new Date('2026-12-02T10:00:00Z'));

		const answer = await read(listId, '?completed=true');

		expect(titles(answer.tasks)).toEqual(['Open']);
		expect(titles(answer.completed!)).toEqual(['Second', ['First', ['Its Subtask']]]);
	});

	it('gives every Task its shortId among all the User’s Tasks, Completed ones too', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const otherList = createList(scope(), { name: 'Other' }).id;
		const id = (prefix: string) => `${prefix}-0000-4000-8000-000000000000`;
		createTask(scope(), { id: id('3f9a0000'), listId, title: 'Here' });
		createTask(scope(), { id: id('c0de0000'), listId, title: 'Alone' });
		const done = createTask(scope(), { id: id('3f9a1111'), listId: otherList, title: 'Done' });
		completeTask(scope(), done!.upserted[0].id);

		const answer = await read(listId);

		expect(answer.tasks.map((task) => [task.title, task.shortId])).toEqual([
			['Alone', 'c0de'],
			['Here', '3f9a0']
		]);
	});

	it('finds the List by name or prefix, and refuses one that isn’t the User’s', async () => {
		const listId = createList(scope(), { name: 'Groceries' }).id;
		createList({ db, userId: insertUser(db, 'bob').id }, { name: 'Work' });

		expect((await read('groceries')).list.id).toBe(listId);
		expect((await read(listId.slice(0, 6))).list.id).toBe(listId);
		expect(await failure('Work')).toMatchObject({ status: 404, body: { code: 'list_not_found' } });
	});

	it('refuses a malformed completed or timeZone', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		expect((await failure(listId, '?completed=yes')).status).toBe(400);
		expect((await failure(listId, '?timeZone=Mars/Base')).status).toBe(400);
	});
});
