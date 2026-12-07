import { json, type RequestEvent } from '@sveltejs/kit';
import type { Handle } from '@sveltejs/kit/hooks';
import { describe, expect, it } from 'vitest';
import packageJson from '../../../package.json' with { type: 'json' };
import { createApiHeadersHandle, TASKS_VERSION } from './api-headers';

function handle(
	pathname: string,
	{ language, acceptLanguage }: { language?: 'en' | 'de'; acceptLanguage?: string } = {}
) {
	const url = new URL(pathname, 'http://localhost');
	const event = {
		url,
		request: new Request(url, {
			headers: acceptLanguage ? { 'accept-language': acceptLanguage } : {}
		}),
		locals: language ? { language } : {}
	} as unknown as RequestEvent;
	return createApiHeadersHandle('1.2.3')({
		event,
		resolve: () => json({ ok: true })
	} as unknown as Parameters<Handle>[0]);
}

describe('createApiHeadersHandle', () => {
	it('gives an /api answer Tasks-Version and the request’s Language', async () => {
		const response = await handle('/api/lists', { language: 'de', acceptLanguage: 'en' });

		expect(response.headers.get('tasks-version')).toBe('1.2.3');
		expect(response.headers.get('content-language')).toBe('de');
	});

	it('takes the Language from Accept-Language on an answer made before the language hook ran', async () => {
		const german = await handle('/api/lists', { acceptLanguage: 'de-DE,de;q=0.9' });
		const none = await handle('/api/lists');

		expect(german.headers.get('content-language')).toBe('de');
		expect(none.headers.get('content-language')).toBe('en');
	});

	it('leaves pages alone', async () => {
		const response = await handle('/settings', { language: 'de' });

		expect(response.headers.get('tasks-version')).toBeNull();
		expect(response.headers.get('content-language')).toBeNull();
	});

	it('is package.json’s version by default', () => {
		expect(TASKS_VERSION).toBe(packageJson.version);
	});
});
