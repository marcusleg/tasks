// THROWAWAY SPIKE for research ticket #119.
import type { RequestHandler } from './$types';
import { serveMcp } from '#lib/server/mcp-spike.js';

// One handler for every method: the SDK answers GET/DELETE (2025-era session
// operations) with 405 itself, so nothing is lost by forwarding them.
export const fallback: RequestHandler = ({ request }) => serveMcp(request);
export const POST: RequestHandler = ({ request }) => serveMcp(request);
