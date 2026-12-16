/**
 * Stable codes for the few errors a User can run into through the normal UI, or through the CLI's
 * references (ADR 0007). The server sends one next to its English `message` (`{ message, code }`,
 * SvelteKit's `error(status, { message, code })`) and the browser shows its own translation
 * (`#lib/client/api-errors`). Everything else, such as a wrong content type or a field of the
 * wrong type, can only come from a hand-made request and stays English with no code.
 */
export const API_ERROR_CODES = [
	// Someone, probably another tab, deleted it meanwhile.
	'access_token_not_found',
	'calendar_link_not_found',
	'list_not_found',
	'task_not_found',
	'task_or_list_not_found',
	// Stale state, e.g. a parent completed elsewhere: the Task can't be added or moved there, or
	// can't repeat.
	'move_not_allowed',
	'parent_unavailable',
	'recurrence_not_allowed',
	// A Calendar Link names a List that is gone.
	'calendar_link_list_not_found',
	// Clearing the last date of a recurring Task.
	'recurrence_needs_date',
	// Undo (ADR 0004): nothing to undo any more, the List is gone, or the state has moved on.
	'undo_list_gone',
	'undo_state_changed',
	'undo_unavailable',
	// `tasks agenda --from` a day after `--to` (ADR 0007).
	'agenda_from_after_to',
	// A short id or List name the CLI sent that fits more than one (ADR 0007); the browser sends
	// full ids. The answer lists the `candidates`.
	'ambiguous'
] as const;

export type ApiErrorCode = (typeof API_ERROR_CODES)[number];

export function isApiErrorCode(value: unknown): value is ApiErrorCode {
	return API_ERROR_CODES.includes(value as ApiErrorCode);
}
