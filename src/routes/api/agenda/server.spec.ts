import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { dateOnly, timedPlannedDate } from '#lib/domain/dates.js';
import type { Db } from '#lib/server/db/client.js';
import type { User } from '#lib/server/db/schema.js';
import { createList } from '#lib/server/lists.js';
import { completeTask, createTask } from '#lib/server/tasks.js';
import { createTestDb, insertUser } from '#lib/server/testing/index.js';

let db: Db;
vi.mock('#lib/server/db.js', () => ({ getDb: () => db }));

const { GET } = await import('./+server');

let alice: User;
let listId: string;

beforeEach(() => {
	// Wednesday 9 December 2026, 23:30 in UTC: already Thursday in Berlin.
	vi.useFakeTimers({ now: new Date('2026-12-09T23:30:00Z'), toFake: ['Date'] });
	db = createTestDb();
	alice = insertUser(db, 'alice');
	listId = createList(scope(), { name: 'Chores' }).id;
});

afterEach(() => {
	vi.useRealTimers();
});

const scope = (user = alice) => ({ db, userId: user.id });
const add = (title: string, extra = {}) =>
	createTask(scope(), { listId, title, ...extra })!.upserted[0];

type Read = { title: string; shortId: string; parentTitle: string | null };
type Answer = {
	from: string;
	to: string;
	overdue: Read[];
	days: { date: string; tasks: Read[] }[];
};

function get(query = '') {
	const url = new URL(`http://localhost/api/agenda${query}`);
	return GET({
		locals: { user: alice, dateLocale: 'en' },
		request: new Request(url),
		url,
		params: {}
	} as unknown as Parameters<typeof GET>[0]);
}

async function read(query = '') {
	const response = await get(query);
	expect(response.status).toBe(200);
	return (await response.json()) as Answer;
}

const shape = ({ overdue, days }: Answer) => [
	['overdue', overdue.map((task) => task.title)],
	...days.map((day) => [day.date, day.tasks.map((task) => task.title)])
];

describe('GET /api/agenda', () => {
	it('defaults to the viewer’s today and the next 7 days, Overdue first', async () => {
		add('Overdue', { due: dateOnly('2026-12-01') });
		add('Wednesday', { planned: dateOnly('2026-12-09') });
		add('Thursday', { planned: dateOnly('2026-12-10') });
		add('Next Thursday', { due: dateOnly('2026-12-17') });
		add('Too late', { planned: dateOnly('2026-12-18') });
		completeTask(scope(), add('Done', { planned: dateOnly('2026-12-11') }).id);
		const bob = scope(insertUser(db, 'bob'));
		const bobs = createList(bob, { name: 'Bob’s' }).id;
		createTask(bob, { listId: bobs, title: 'Not yours', planned: dateOnly('2026-12-11') });

		const answer = await read('?timeZone=Europe/Berlin');

		expect([answer.from, answer.to]).toEqual(['2026-12-10', '2026-12-17']);
		expect(shape(answer)).toEqual([
			['overdue', ['Overdue']],
			['2026-12-10', ['Thursday']],
			['2026-12-17', ['Next Thursday']]
		]);
	});

	it('counts days in the viewer’s zone, UTC without one', async () => {
		add('Wednesday', { planned: dateOnly('2026-12-09') });

		expect((await read()).from).toBe('2026-12-09');
		expect(shape(await read())).toEqual([
			['overdue', []],
			['2026-12-09', ['Wednesday']]
		]);
	});

	it('takes a range, with Overdue only when it starts today or earlier', async () => {
		add('Overdue', { due: dateOnly('2026-12-01') });
		add('January', { planned: timedPlannedDate('2027-01-04T09:00', 'Europe/Berlin') });

		expect(shape(await read('?from=2027-01-01&to=2027-01-31&timeZone=Europe/Berlin'))).toEqual([
			['overdue', []],
			['2027-01-04', ['January']]
		]);
		expect(shape(await read('?from=2026-12-01&to=2027-01-31&timeZone=Europe/Berlin'))).toEqual([
			['overdue', ['Overdue']],
			['2027-01-04', ['January']]
		]);
		// Without `to`, the range is 7 days from `from`.
		expect((await read('?from=2027-01-01')).to).toBe('2027-01-08');
	});

	it('includes Subtasks with their parent’s title', async () => {
		const party = add('Plan party');
		add('Invite people', { parentId: party.id, planned: dateOnly('2026-12-11') });

		const { days } = await read('?timeZone=Europe/Berlin');

		expect(days[0].tasks).toMatchObject([{ title: 'Invite people', parentTitle: 'Plan party' }]);
		expect(days[0].tasks[0].shortId).toHaveLength(4);
	});

	it('refuses a malformed or reversed range', () => {
		for (const query of ['?from=tomorrow', '?to=2026-13-01', '?from=2027-01-02&to=2027-01-01']) {
			expect(() => get(query), query).toThrow(expect.objectContaining({ status: 400 }));
		}
		// A reversed range is one a User can type (`tasks agenda --from fri --to mon`).
		expect(() => get('?from=2027-01-02&to=2027-01-01')).toThrow(
			expect.objectContaining({ body: expect.objectContaining({ code: 'agenda_from_after_to' }) })
		);
	});
});
