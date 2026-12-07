import { spawn } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { expect, type Page } from '@playwright/test';
import { loginAs } from './auth';
import { appOrigin } from './env';

/** The debug build of the CLI, which `e2e/global-setup.ts` makes with `cargo build` in `cli/`. */
export const cliBinary = resolve('cli/target/debug/tasks');

export interface CliResult {
	code: number | null;
	stdout: string;
	stderr: string;
}

/** Runs `tasks …args` with its own config directory. Assertions read `--json`, never text. */
export type Tasks = ((...args: string[]) => Promise<CliResult>) & {
	/** Runs `tasks login` again with the same config directory, approving it in `page`. */
	login(page: Page): Promise<void>;
};

function run(
	configDir: string,
	args: string[],
	onStderr?: (text: string) => void
): Promise<CliResult> {
	const child = spawn(cliBinary, args, {
		env: { ...process.env, TASKS_CONFIG_DIR: configDir, LANG: 'en_US.UTF-8', NO_COLOR: '1' },
		stdio: ['ignore', 'pipe', 'pipe']
	});
	let stdout = '';
	let stderr = '';
	child.stdout.setEncoding('utf8').on('data', (chunk: string) => (stdout += chunk));
	child.stderr.setEncoding('utf8').on('data', (chunk: string) => {
		stderr += chunk;
		onStderr?.(stderr);
	});
	return new Promise((done, fail) => {
		child.on('error', fail);
		child.on('close', (code) => done({ code, stdout, stderr }));
	});
}

/**
 * Signs a CLI in the way a User does (ADR 0006): `tasks login --no-browser`, then the printed URL
 * in `page`, which must be signed in, and Allow.
 */
async function signIn(page: Page, configDir: string): Promise<void> {
	let printed!: (url: string) => void;
	const authorizeUrl = new Promise<string>((resolve) => (printed = resolve));
	const login = run(configDir, ['login', appOrigin, '--no-browser', '--json'], (stderr) => {
		const url = /https?:\/\/\S+\/cli\/authorize\?\S+/.exec(stderr)?.[0];
		if (url) printed(url);
	});

	const url = await Promise.race([
		authorizeUrl,
		login.then((result) => {
			throw new Error(`tasks login exited before printing a URL: ${JSON.stringify(result)}`);
		})
	]);
	await page.goto(url);
	await page.getByRole('button', { name: 'Allow' }).click();

	const result = await login;
	expect(result.code, result.stderr).toBe(0);
	expect(JSON.parse(result.stdout)).toMatchObject({ url: appOrigin });
}

/**
 * Signs `page` in as a new User and a CLI in as them, through the real flow; returns the CLI's
 * `tasks(...args)` runner.
 */
export async function cli(page: Page): Promise<Tasks> {
	await loginAs(page);
	const configDir = mkdtempSync(join(tmpdir(), 'tasks-cli-'));
	await signIn(page, configDir);
	return Object.assign((...args: string[]) => run(configDir, args), {
		login: (page: Page) => signIn(page, configDir)
	});
}
