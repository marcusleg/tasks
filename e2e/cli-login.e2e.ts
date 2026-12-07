import { expect, test } from './fixtures';
import { cli } from './cli';

test('after tasks logout, Settings no longer lists the token and the CLI is signed out', async ({
	page
}) => {
	const tasks = await cli(page);
	const tokens = page.getByRole('region', { name: 'Access Tokens' }).getByRole('article');
	await page.goto('/settings');
	await expect(tokens).toHaveCount(1);

	const logout = await tasks('logout', '--json');
	expect(logout.code, logout.stderr).toBe(0);
	expect(JSON.parse(logout.stdout)).toMatchObject({ signedOut: true });

	await page.reload();
	await expect(tokens).toHaveCount(0);
	const lists = await tasks('lists', '--json');
	expect(lists.code).toBe(1);
	expect(lists.stdout).toBe('');
	expect(JSON.parse(lists.stderr)).toMatchObject({
		error: { code: 'not_signed_in', message: expect.stringMatching(/^Not signed in/) }
	});
});

test('logging in twice with the same config leaves one token', async ({ page }) => {
	const tasks = await cli(page);

	await tasks.login(page);

	await page.goto('/settings');
	await expect(
		page.getByRole('region', { name: 'Access Tokens' }).getByRole('article')
	).toHaveCount(1);
	const lists = await tasks('lists', '--json');
	expect(lists.code, lists.stderr).toBe(0);
});
