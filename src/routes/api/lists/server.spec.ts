import { beforeEach, describe, expect, it, vi } from 'vitest';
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

const scope = (user = alice) => ({ db, userId: user.id });

async function get(user = alice) {
	const url = new URL('http://localhost/api/lists');
	const response = await GET({
		locals: { user },
		request: new Request(url),
		url,
		params: {}
	} as unknown as Parameters<typeof GET>[0]);
	expect(response.status).toBe(200);
	return (await response.json()) as {
		lists: { id: string; name: string; shortId: string; openCount: number; totalCount: number }[];
	};
}

describe('GET /api/lists', () => {
	it('answers the User’s Lists in List order', async () => {
		const work = createList(scope(), { name: 'Work' });
		const home = createList(scope(), { name: 'Home' });
		const errands = createList(scope(), { name: 'Errands' });
		updateList(scope(), errands.id, { move: { before: work.id } });
		createList(scope(insertUser(db, 'bob')), { name: 'Bob’s' });

		const { lists } = await get();

		expect(lists.map((list) => [list.id, list.name])).toEqual([
			[errands.id, 'Errands'],
			[work.id, 'Work'],
			[home.id, 'Home']
		]);
	});

	it('counts open and all Tasks, Subtasks and Completed ones included', async () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const emptyId = createList(scope(), { name: 'Empty' }).id;
		const parent = createTask(scope(), { listId, title: 'Parent' })!.upserted[0];
		createTask(scope(), { listId, title: 'Child', parentId: parent.id });
		const done = createTask(scope(), { listId, title: 'Done' })!.upserted[0];
		completeTask(scope(), done.id);

		const { lists } = await get();

		expect(lists.map((list) => [list.id, list.openCount, list.totalCount])).toEqual([
			[listId, 2, 3],
			[emptyId, 0, 0]
		]);
	});

	it('gives each List the shortest unique prefix of 4+ characters as its shortId', async () => {
		const ids = [
			'3f9a1111-0000-4000-8000-000000000000',
			'3f9a1234-0000-4000-8000-000000000000',
			'b21c0000-0000-4000-8000-000000000000'
		];
		for (const id of ids) createList(scope(), { id, name: id });
		// Another User's List never makes a prefix longer.
		createList(scope(insertUser(db, 'bob')), {
			id: 'b21c9999-0000-4000-8000-000000000000',
			name: 'Bob’s'
		});

		const { lists } = await get();

		expect(lists.map((list) => list.shortId)).toEqual(['3f9a11', '3f9a12', 'b21c']);
	});
});
