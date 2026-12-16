import { beforeEach, describe, expect, it, vi } from 'vitest';
import { dateOnly } from '#lib/domain/dates.js';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import { createList } from '#lib/server/lists.js';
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

type Read = { title: string; shortId: string; parentTitle: string | null };

async function get(query = '') {
	const url = new URL(`http://localhost/api/priority${query}`);
	const response = await GET({
		locals: { user: alice, dateLocale: 'en' },
		request: new Request(url),
		url,
		params: {}
	} as unknown as Parameters<typeof GET>[0]);
	expect(response.status).toBe(200);
	return (await response.json()) as { groups: { priority: string; tasks: Read[] }[] };
}

describe('GET /api/priority', () => {
	it('groups the open Tasks with a Priority from all Lists, in the app’s order', async () => {
		const work = createList(scope(), { name: 'Work' }).id;
		const home = createList(scope(), { name: 'Home' }).id;
		const add = (listId: string, title: string, extra = {}) =>
			createTask(scope(), { listId, title, ...extra })!.upserted[0];
		add(work, 'Report', { priority: 'high', planned: dateOnly('2027-01-05') });
		add(home, 'Taxes', { priority: 'high', planned: dateOnly('2027-01-02') });
		const party = add(home, 'Party');
		add(home, 'Cake', { priority: 'low', parentId: party.id });
		add(home, 'No priority');
		completeTask(scope(), add(work, 'Done', { priority: 'high' }).id);
		const bob = scope(insertUser(db, 'bob'));
		const bobs = createList(bob, { name: 'Bob’s' }).id;
		createTask(bob, { listId: bobs, title: 'Not yours', priority: 'high' });

		const { groups } = await get('?timeZone=Europe/Berlin');

		expect(
			groups.map((group) => [
				group.priority,
				group.tasks.map((task) => [task.title, task.parentTitle])
			])
		).toEqual([
			[
				'high',
				[
					['Taxes', null],
					['Report', null]
				]
			],
			['medium', []],
			['low', [['Cake', 'Party']]]
		]);
		expect(groups[0].tasks[0].shortId).toHaveLength(4);
	});
});
