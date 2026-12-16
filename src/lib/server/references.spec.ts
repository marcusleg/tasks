import { beforeEach, describe, expect, it } from 'vitest';
import type { Db } from './db/client.js';
import type { User } from './db/schema.js';
import { createList } from './lists.js';
import { listShortIds, resolveList, resolveTask, taskShortIds } from './references.js';
import { completeTask, createTask } from './tasks.js';
import { createTestDb, insertUser } from './testing/index.js';

let db: Db;
let alice: User;

beforeEach(() => {
	db = createTestDb();
	alice = insertUser(db, 'alice');
});

const scope = (user = alice) => ({ db, userId: user.id });

/** What a resolver throws: SvelteKit's `error()`. */
function failure(run: () => unknown) {
	try {
		run();
	} catch (cause) {
		return cause as {
			status: number;
			body: { code?: string; message: string; candidates?: unknown[] };
		};
	}
	throw new Error('Expected an error');
}

const id = (prefix: string) =>
	`${prefix}${'0'.repeat(8 - prefix.length)}-0000-4000-8000-000000000000`;

describe('resolveTask', () => {
	let listId: string;
	const task = (taskId: string, title = taskId) =>
		createTask(scope(), { id: taskId, listId, title })!.upserted[0];

	beforeEach(() => {
		listId = createList(scope(), { name: 'Chores' }).id;
	});

	it('takes a full id', () => {
		const milk = task(id('3f9a1'), 'Milk');
		expect(resolveTask(scope(), milk.id)).toBe(milk.id);
	});

	it('takes a unique prefix of 4+ characters, in any case', () => {
		const milk = task(id('3f9a1'));
		task(id('b21c'));
		expect(resolveTask(scope(), '3f9a')).toBe(milk.id);
		expect(resolveTask(scope(), '3F9A1')).toBe(milk.id);
	});

	it('is a 404 with the route’s code for a prefix that is too short or matches nothing', () => {
		task(id('3f9a1'));
		for (const ref of ['3f9', 'ffff', crypto.randomUUID()]) {
			const missing = failure(() => resolveTask(scope(), ref));
			expect([missing.status, missing.body.code]).toEqual([404, 'task_not_found']);
		}
		const moved = failure(() => resolveTask(scope(), 'ffff', 'task_or_list_not_found'));
		expect(moved.body.code).toBe('task_or_list_not_found');
	});

	it('never finds another User’s Task', () => {
		const bob = scope(insertUser(db, 'bob'));
		const bobsList = createList(bob, { name: 'Bob’s' }).id;
		createTask(bob, { id: id('3f9a'), listId: bobsList, title: 'Not yours' });

		expect(failure(() => resolveTask(scope(), '3f9a')).status).toBe(404);
		expect(failure(() => resolveTask(scope(), id('3f9a'))).status).toBe(404);
	});

	it('answers an ambiguous prefix with the candidates, Completed Tasks included', () => {
		task(id('3f9a1'), 'Milk');
		const done = task(id('3f9a2'), 'Bread');
		completeTask(scope(), done.id);
		task(id('b21c'), 'Other');

		const ambiguous = failure(() => resolveTask(scope(), '3f9a'));

		expect(ambiguous.status).toBe(400);
		expect(ambiguous.body.code).toBe('ambiguous');
		expect(ambiguous.body.candidates).toEqual([
			{ id: id('3f9a1'), shortId: '3f9a1', title: 'Milk' },
			{ id: id('3f9a2'), shortId: '3f9a2', title: 'Bread' }
		]);
	});
});

describe('resolveList', () => {
	it('takes a full id, a unique prefix, or a name in any case', () => {
		const groceries = createList(scope(), { id: id('3f9a'), name: 'Groceries' });
		createList(scope(), { id: id('b21c'), name: 'Work' });

		expect(resolveList(scope(), groceries.id)).toBe(groceries.id);
		expect(resolveList(scope(), '3f9a')).toBe(groceries.id);
		expect(resolveList(scope(), 'groceries')).toBe(groceries.id);
		expect(resolveList(scope(), 'GROCERIES')).toBe(groceries.id);
	});

	it('is a 404 with list_not_found for a name or prefix nobody has', () => {
		createList(scope(), { name: 'Groceries' });
		createList(scope(insertUser(db, 'bob')), { name: 'Work' });
		for (const ref of ['Groceries list', 'Work', 'ffff']) {
			const missing = failure(() => resolveList(scope(), ref));
			expect([missing.status, missing.body.code]).toEqual([404, 'list_not_found']);
		}
	});

	it('answers a name two Lists share with both as candidates', () => {
		createList(scope(), { id: id('3f9a'), name: 'Work' });
		createList(scope(), { id: id('b21c'), name: 'work' });
		createList(scope(), { id: id('c0de'), name: 'Home' });

		const ambiguous = failure(() => resolveList(scope(), 'Work'));

		expect([ambiguous.status, ambiguous.body.code]).toEqual([400, 'ambiguous']);
		expect(ambiguous.body.candidates).toEqual([
			{ id: id('3f9a'), shortId: '3f9a', name: 'Work' },
			{ id: id('b21c'), shortId: 'b21c', name: 'work' }
		]);
	});

	it('treats a name and another List’s prefix alike: both are candidates', () => {
		createList(scope(), { id: id('cafe1'), name: 'Coffee' });
		createList(scope(), { id: id('b21c'), name: 'cafe' });

		expect(failure(() => resolveList(scope(), 'cafe')).body.code).toBe('ambiguous');
	});
});

describe('short ids', () => {
	it('are unique among all of the User’s Tasks, Completed ones included', () => {
		const listId = createList(scope(), { name: 'Chores' }).id;
		const open = createTask(scope(), { id: id('3f9a1'), listId, title: 'Open' })!.upserted[0];
		const done = createTask(scope(), { id: id('3f9a2'), listId, title: 'Done' })!.upserted[0];
		completeTask(scope(), done.id);

		const short = taskShortIds(scope());

		expect([short.get(open.id), short.get(done.id)]).toEqual(['3f9a1', '3f9a2']);
	});

	it('of Lists are counted among Lists only', () => {
		const list = createList(scope(), { id: id('3f9a1'), name: 'Chores' });
		createTask(scope(), { id: id('3f9a2'), listId: list.id, title: 'Task' });

		expect(listShortIds(scope()).get(list.id)).toBe('3f9a');
	});
});
