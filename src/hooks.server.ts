import { sequence, type ServerInit } from '@sveltejs/kit/hooks';
import { createApiHeadersHandle } from '#lib/server/api-headers.js';
import { getAuthConfig } from '#lib/server/auth/config.js';
import { createAuthHandle } from '#lib/server/auth/guard.js';
import { getDb, initDb } from '#lib/server/db.js';
import { createLanguageHandle } from '#lib/server/language.js';

export const init: ServerInit = () => {
	// Fail fast: without the OIDC settings nobody could ever sign in.
	getAuthConfig();
	initDb();
};

export const handle = sequence(
	// First, so that it also reaches the answers the auth guard makes itself.
	createApiHeadersHandle(),
	createAuthHandle({ db: getDb, config: getAuthConfig }),
	// After auth, which reads the User's stored choice together with their session.
	createLanguageHandle({ preference: (event) => event.locals.languagePreference })
);
