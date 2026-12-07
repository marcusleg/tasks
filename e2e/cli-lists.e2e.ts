import packageJson from '../package.json' with { type: 'json' };
import { expect, test } from './fixtures';
import { loginAs } from './auth';
import { cli } from './cli';
import { appOrigin } from './env';

interface ListJson {
	id: string;
	name: string;
	shortId: string;
	openCount: number;
	totalCount: number;
}

test('tasks lists answers the User’s Lists with short ids and counts', async ({ page }) => {
	const tasks = await cli(page);

	// A second List with an open Task, an open Subtask and a Completed Task.
	const created = await page.request.post('/api/lists', { data: { name: 'Groceries' } });
	const groceries = (await created.json()).list.id as string;
	const add = async (title: string, parentId?: string) => {
		const response = await page.request.post('/api/tasks', {
			data: { listId: groceries, title, parentId }
		});
		return (await response.json()).upserted[0].id as string;
	};
	const milk = await add('Milk');
	await add('Oat milk', milk);
	const bread = await add('Bread');
	expect((await page.request.post(`/api/tasks/${bread}/complete`, { data: {} })).ok()).toBe(true);

	const result = await tasks('lists', '--json');

	expect(result.code, result.stderr).toBe(0);
	const { lists } = JSON.parse(result.stdout) as { lists: ListJson[] };
	expect(lists.map(({ name, openCount, totalCount }) => ({ name, openCount, totalCount }))).toEqual(
		[
			{ name: 'My Tasks', openCount: 0, totalCount: 0 },
			{ name: 'Groceries', openCount: 2, totalCount: 3 }
		]
	);
	for (const list of lists) {
		expect(list.shortId.length).toBeGreaterThanOrEqual(4);
		expect(list.id.startsWith(list.shortId)).toBe(true);
	}
	expect(lists[1].id).toBe(groceries);
});

test('every /api answer carries Tasks-Version and Content-Language, a refusal too', async ({
	page,
	playwright
}) => {
	await loginAs(page);
	const { version } = packageJson;

	const signedIn = await page.request.get('/api/lists', { headers: { 'accept-language': 'de' } });
	expect(signedIn.status()).toBe(200);
	expect(signedIn.headers()).toMatchObject({ 'tasks-version': version, 'content-language': 'de' });

	const anonymous = await playwright.request.newContext({ baseURL: appOrigin });
	const refused = await anonymous.get('/api/lists', { headers: { 'accept-language': 'de-DE' } });
	expect(refused.status()).toBe(401);
	expect(refused.headers()).toMatchObject({ 'tasks-version': version, 'content-language': 'de' });
	await anonymous.dispose();
});
