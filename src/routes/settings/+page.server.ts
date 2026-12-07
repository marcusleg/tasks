import { ACCESS_TOKENS_DEPENDENCY, CALENDAR_LINKS_DEPENDENCY } from '#lib/dependencies.js';
import { getAccessTokens, serializeAccessToken } from '#lib/server/access-tokens.js';
import { getAuthConfig } from '#lib/server/auth/config.js';
import { getCalendarLinks, serializeCalendarLink } from '#lib/server/calendar-links.js';
import { userScope } from '#lib/server/scope.js';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = ({ locals, depends }) => {
	depends(CALENDAR_LINKS_DEPENDENCY, ACCESS_TOKENS_DEPENDENCY);
	const { origin } = getAuthConfig();
	const scope = userScope(locals);
	return {
		// Read with the session (see `validateSessionToken`), so no extra query.
		languagePreference: locals.languagePreference,
		calendarLinks: getCalendarLinks(scope).map((link) => serializeCalendarLink(link, origin)),
		accessTokens: getAccessTokens(scope).map(serializeAccessToken)
	};
};
