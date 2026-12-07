import { createHash, randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { APIRequestContext, Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { loginAs } from './auth';

/**
 * Plays the CLI's part in `tasks login` (ADR 0006): listens on a random 127.0.0.1 port, builds the
 * authorize URL with a PKCE challenge, and resolves with the query the browser brings back.
 */
async function cliLogin(name = 'alice@laptop') {
	const verifier = randomBytes(32).toString('base64url');
	const state = randomBytes(16).toString('base64url');
	let received!: (query: URLSearchParams) => void;
	const callback = new Promise<URLSearchParams>((resolve) => (received = resolve));
	const server = createServer((request, response) => {
		const url = new URL(request.url ?? '/', 'http://127.0.0.1');
		if (url.pathname !== '/callback') return void response.writeHead(404).end();
		response.writeHead(200, { 'content-type': 'text/plain' }).end('You can close this tab.');
		received(url.searchParams);
	});
	await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
	const { port } = server.address() as AddressInfo;
	const query = new URLSearchParams({
		port: String(port),
		state,
		code_challenge: createHash('sha256').update(verifier).digest('base64url'),
		name
	});
	return {
		verifier,
		state,
		authorizeUrl: `/cli/authorize?${query}`,
		/** The callback's query, once the browser got there; closes the listener. */
		callback: async () => {
			try {
				return await callback;
			} finally {
				server.close();
			}
		}
	};
}

/** Signs a CLI in through the page, which must already be signed in; returns its token. */
async function signInCli(page: Page, request: APIRequestContext, name?: string) {
	const cli = await cliLogin(name);
	await page.goto(cli.authorizeUrl);
	await page.getByRole('button', { name: 'Allow' }).click();
	const callback = await cli.callback();
	expect(callback.get('state')).toBe(cli.state);

	const response = await request.post('/api/cli/token', {
		data: { code: callback.get('code'), code_verifier: cli.verifier }
	});
	expect(response.status()).toBe(200);
	const { token } = (await response.json()) as { token: string };
	expect(token).toMatch(/^tasks_[A-Za-z0-9_-]{43,}$/);
	return { token, code: callback.get('code'), verifier: cli.verifier };
}

const bearer = (token: string) => ({ authorization: `Bearer ${token}` });

test('a CLI signs in through the browser, uses its Access Token, and is revoked in Settings', async ({
	page,
	request
}) => {
	await loginAs(page);
	const { token, code, verifier } = await signInCli(page, request, 'alice@laptop');

	// The code was single-use.
	const again = await request.post('/api/cli/token', { data: { code, code_verifier: verifier } });
	expect(again.status()).toBe(400);

	// The Access Token works on the Task endpoints, as the User.
	const title = `From the CLI ${Date.now()}`;
	const listResponse = await request.post('/api/lists', {
		headers: bearer(token),
		data: { name: 'CLI' }
	});
	expect(listResponse.status()).toBe(201);
	const { list } = await listResponse.json();
	const created = await request.post('/api/tasks', {
		headers: bearer(token),
		data: { listId: list.id, title: 'Draft' }
	});
	expect(created.status()).toBe(201);
	const taskId = (await created.json()).upserted[0].id as string;
	const patched = await request.patch(`/api/tasks/${taskId}`, {
		headers: bearer(token),
		data: { title }
	});
	expect(patched.status()).toBe(200);
	expect((await patched.json()).upserted[0].title).toBe(title);
	await page.goto(`/?task=${taskId}`);
	await expect(page.getByRole('button', { name: title, exact: true })).toBeVisible();

	// …but not on the Calendar Link endpoints.
	const calendar = await request.post('/api/calendar-links', {
		headers: bearer(token),
		data: { name: 'Sneaky' }
	});
	expect(calendar.status()).toBe(401);

	// Settings lists it, used today.
	await page.goto('/settings');
	const section = page.getByRole('region', { name: 'Access Tokens' });
	const card = section.getByRole('article', { name: 'alice@laptop' });
	await expect(card).toBeVisible();
	await expect(card.getByText('never')).toHaveCount(0);

	// Revoking it signs the CLI out.
	await card.getByRole('button', { name: 'Revoke' }).click();
	const revoked = page.waitForResponse(
		(r) => r.url().includes('/api/access-tokens/') && r.request().method() === 'DELETE'
	);
	await page.getByRole('dialog').getByRole('button', { name: 'Revoke', exact: true }).click();
	expect((await revoked).status()).toBe(204);
	await expect(card).toHaveCount(0);

	const afterRevoke = await request.patch(`/api/tasks/${taskId}`, {
		headers: bearer(token),
		data: { title: 'Too late' }
	});
	expect(afterRevoke.status()).toBe(401);
	await page.reload();
	await expect(section.getByRole('article')).toHaveCount(0);
	await expect(section.getByText('No Access Tokens yet.')).toBeVisible();
});

test('Cancel on the approval page sends access_denied and creates no token', async ({ page }) => {
	await loginAs(page);
	const cli = await cliLogin('bob@desktop');

	await page.goto(cli.authorizeUrl);
	await expect(page.getByText('Allow tasks CLI on bob@desktop')).toBeVisible();
	await page.getByRole('button', { name: 'Cancel' }).click();
	const callback = await cli.callback();

	expect(callback.get('error')).toBe('access_denied');
	expect(callback.get('state')).toBe(cli.state);
	expect(callback.has('code')).toBe(false);
	await page.goto('/settings');
	await expect(page.getByText('No Access Tokens yet.')).toBeVisible();
});

test('logging out revokes the presenting Access Token only', async ({ page, request }) => {
	await loginAs(page);
	const laptop = await signInCli(page, request, 'laptop');
	const desktop = await signInCli(page, request, 'desktop');

	// SvelteKit refuses a DELETE without a content type unless it comes with the app's Origin, so
	// a client outside the browser says it speaks JSON.
	const logout = await request.delete('/api/cli/token', {
		headers: { ...bearer(laptop.token), 'content-type': 'application/json' }
	});
	expect(logout.status()).toBe(204);

	const list = { data: { name: 'Still here' } };
	expect(
		(await request.post('/api/lists', { ...list, headers: bearer(laptop.token) })).status()
	).toBe(401);
	expect(
		(await request.post('/api/lists', { ...list, headers: bearer(desktop.token) })).status()
	).toBe(201);
	await page.goto('/settings');
	const section = page.getByRole('region', { name: 'Access Tokens' });
	await expect(section.getByRole('article')).toHaveText([/desktop/]);
});

test('a signed-out User signs in first and then sees the approval page', async ({ page }) => {
	const cli = await cliLogin();
	await page.goto(cli.authorizeUrl);
	await expect(page).toHaveURL(/\/auth\/login\?returnTo=/);

	await loginAs(page, {}, { returnTo: cli.authorizeUrl });

	await expect(page.getByRole('button', { name: 'Allow' })).toBeVisible();
	await expect(page).toHaveURL(cli.authorizeUrl);
});

test.describe('in German', () => {
	test.use({ locale: 'de-DE' });

	test('the approval page and Settings speak German', async ({ page, request }) => {
		await loginAs(page);
		const cli = await cliLogin('alice@laptop');
		await page.goto(cli.authorizeUrl);
		await expect(page.getByRole('heading', { name: 'CLI anmelden' })).toBeVisible();
		await expect(
			page.getByText(
				'Darf die tasks-CLI auf alice@laptop deine Listen und Aufgaben lesen und ändern?'
			)
		).toBeVisible();
		await expect(page.getByRole('button', { name: 'Abbrechen' })).toBeVisible();
		await page.getByRole('button', { name: 'Erlauben' }).click();
		const callback = await cli.callback();
		const exchanged = await request.post('/api/cli/token', {
			data: { code: callback.get('code'), code_verifier: cli.verifier }
		});
		expect(exchanged.status()).toBe(200);

		await page.goto('/settings');
		const section = page.getByRole('region', { name: 'Zugriffstokens' });
		const card = section.getByRole('article', { name: 'alice@laptop' });
		await expect(card.getByText('Zuletzt verwendet')).toBeVisible();
		await expect(card.getByText('nie')).toBeVisible();
		await expect(card.getByRole('button', { name: 'Widerrufen' })).toBeVisible();
	});
});
