/**
 * The headers every `/api` answer carries for the CLI: `Tasks-Version`, so a CLI can warn when it
 * and the server have drifted apart (ADR 0007), and `Content-Language`, the Language the CLI
 * prints that command's output in (CONTEXT.md → Language).
 */
import type { Handle } from '@sveltejs/kit/hooks';
import packageJson from '../../../package.json' with { type: 'json' };
import { resolveLanguage } from './language.js';

/** This server's version: `package.json`'s, which the CLI's `Cargo.toml` follows. */
export const TASKS_VERSION: string = packageJson.version;

function isApi(pathname: string): boolean {
	return pathname === '/api' || pathname.startsWith('/api/');
}

/**
 * The `handle` hook that adds the headers to `/api` answers. It runs first, so that answers the
 * later hooks make themselves (the auth guard's 401) carry them too: their Language then comes
 * from `Accept-Language`, as nobody is signed in.
 */
export function createApiHeadersHandle(version = TASKS_VERSION): Handle {
	return async ({ event, resolve }) => {
		const response = await resolve(event);
		if (!isApi(event.url.pathname)) return response;

		const language =
			event.locals.language ??
			resolveLanguage(event.request.headers.get('accept-language')).language;
		response.headers.set('tasks-version', version);
		response.headers.set('content-language', language);
		return response;
	};
}
