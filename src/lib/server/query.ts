/**
 * Query parameters of the read endpoints (`GET /api/…`). Anything malformed is a 400 naming the
 * parameter, as for a body field (`./http`).
 */
import { error } from '@sveltejs/kit';
import { Temporal } from 'temporal-polyfill';
import { dateOnly, InvalidDateError } from '#lib/domain/dates.js';
import { readTimeZone } from './task-input.js';

/** `?timeZone=`, the viewer's IANA zone, which decides their days; UTC when absent. */
export function queryTimeZone(url: URL): string {
	return readTimeZone({ timeZone: url.searchParams.get('timeZone') ?? undefined }) ?? 'UTC';
}

/** `?<key>=true` or `false`; `false` when absent. */
export function queryBoolean(url: URL, key: string): boolean {
	const value = url.searchParams.get(key);
	if (value === null || value === 'false') return false;
	if (value === 'true') return true;
	error(400, `${key} must be true or false`);
}

/** `?<key>=YYYY-MM-DD`, or `undefined` when absent. */
export function queryDate(url: URL, key: string): Temporal.PlainDate | undefined {
	const value = url.searchParams.get(key);
	if (value === null) return undefined;
	try {
		return dateOnly(value).date;
	} catch (cause) {
		if (cause instanceof InvalidDateError) error(400, `${key}: ${cause.message}`);
		throw cause;
	}
}
