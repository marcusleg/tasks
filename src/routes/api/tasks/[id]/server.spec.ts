import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import { createList } from '#lib/server/lists.js';
import { completeTask, createTask, getTask } from '#lib/server/tasks.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';

let db: Db;
vi.mock('#lib/server/db.js', () => ({ getDb: () => db }));

const { GET, PATCH } = await import('./+server');

let alice: User;
let listId: string;

beforeEach(() => {
	db = createTestDb();
	alice = insertUser(db, 'alice');
	listId = createList(scope(), { name: 'Chores' }).id;
});

const scope = () => ({ db, userId: alice.id });
const id = (prefix: string) => `${prefix}-0000-4000-8000-000000000000`;
const add = (taskId: string, title: string, parentId?: string) =>
	createTask(scope(), { id: taskId, listId, title, parentId })!.upserted[0];

type Read = {
	id: string;
	title: string;
	shortId: string;
	parentTitle: string | null;
	subtasks: { title: string; shortId: string }[];
};

function event(ref: string, init?: RequestInit) {
	const url = new URL(`http://localhost/api/tasks/${ref}`);
	return {
		locals: { user: alice, dateLocale: 'en' },
		request: new Request(url, init),
		url,
		params: { id: ref }
	} as unknown as Parameters<typeof GET>[0];
}

async function read(ref: string): Promise<Read> {
	const response = await GET(event(ref));
	expect(response.status).toBe(200);
	return ((await response.json()) as { task: Read }).task;
}

function failure(ref: string) {
	try {
		GET(event(ref));
	} catch (cause) {
		return cause as { status: number; body: { code?: string; candidates?: unknown[] } };
	}
	throw new Error('Expected an error');
}

describe('GET /api/tasks/[ref]', () => {
	it('answers a Task with its shortId and Subtasks in Custom Order, Completed ones too', async () => {
		const party = add(id('3f9a0000'), 'Plan party');
		add(id('b21c0000'), 'Invite people', party.id);
		const room = add(id('c0de0000'), 'Book room', party.id);
		completeTask(scope(), room.id);

		const task = await read(party.id);

		expect(task).toMatchObject({ id: party.id, shortId: '3f9a', parentTitle: null });
		expect(task.subtasks.map((subtask) => [subtask.title, subtask.shortId])).toEqual([
			['Invite people', 'b21c'],
			['Book room', 'c0de']
		]);
	});

	it('names a Subtask’s parent', async () => {
		const party = add(id('3f9a0000'), 'Plan party');
		const invite = add(id('b21c0000'), 'Invite people', party.id);

		expect(await read(invite.id)).toMatchObject({ parentTitle: 'Plan party', subtasks: [] });
	});

	it('takes a unique prefix, and lists the candidates of an ambiguous one', async () => {
		add(id('3f9a0000'), 'Milk');
		add(id('3f9a1111'), 'Bread');

		expect((await read('3f9a1')).title).toBe('Bread');
		const ambiguous = failure('3f9a');
		expect([ambiguous.status, ambiguous.body.code]).toEqual([400, 'ambiguous']);
		expect(ambiguous.body.candidates).toHaveLength(2);
		expect(failure('ffff').body.code).toBe('task_not_found');
	});
});

describe('PATCH /api/tasks/[ref]', () => {
	it('takes a unique prefix like a full id', async () => {
		const milk = add(id('3f9a0000'), 'Milk');

		const response = await PATCH(
			event('3f9a', {
				method: 'PATCH',
				headers: { 'content-type': 'application/json' },
				body: JSON.stringify({ title: 'Oat milk' })
			})
		);

		expect(response.status).toBe(200);
		expect(getTask(scope(), milk.id)?.title).toBe('Oat milk');
	});
});
