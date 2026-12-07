import { describe, expect, it } from 'vitest';
import { shortIds } from './short-ids';

describe('shortIds', () => {
	it('takes 4 characters when they are unique', () => {
		const ids = ['3f9a0000-aaaa', 'b21c0000-bbbb'];

		expect([...shortIds(ids)]).toEqual([
			['3f9a0000-aaaa', '3f9a'],
			['b21c0000-bbbb', 'b21c']
		]);
	});

	it('grows a prefix until no other id starts with it', () => {
		const ids = ['3f9a1111', '3f9a1234', '3f9b0000', '0000aaaa'];

		const short = shortIds(ids);

		expect(ids.map((id) => short.get(id))).toEqual(['3f9a11', '3f9a12', '3f9b', '0000']);
	});

	it('takes the whole id when another id is a prefix of it, or a short id is all there is', () => {
		const short = shortIds(['abc', 'abcdef', 'abcdeg']);

		expect(short.get('abc')).toBe('abc');
		expect(short.get('abcdef')).toBe('abcdef');
		expect(short.get('abcdeg')).toBe('abcdeg');
	});

	it('is empty for no ids', () => {
		expect(shortIds([]).size).toBe(0);
	});
});
