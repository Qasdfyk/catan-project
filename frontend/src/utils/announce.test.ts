import { describe, expect, it } from 'vitest';
import type { Player } from '../types/game';
import { announcement, newEntries } from './announce';

const ME = { name: 'Ann' } as Player;

describe('newEntries', () => {
    it('gives what was added', () => {
        expect(newEntries(['a', 'b'], ['a', 'b', 'c', 'd'])).toEqual(['c', 'd']);
        expect(newEntries(['a', 'b'], ['a', 'b'])).toEqual([]);
        expect(newEntries([], ['a'])).toEqual(['a']);
    });

    it('matches a log that dropped its oldest lines', () => {
        expect(newEntries(['a', 'b', 'c'], ['b', 'c', 'd'])).toEqual(['d']);
    });
});

describe('announcement', () => {
    it('tells the player what happened to them', () => {
        expect(announcement(['Bob moved the robber.', 'Bob stole a card from Ann.'], ME)).toBe('Bob stole a card from Ann.');
        expect(announcement(['Bob played Monopoly on ore and took 3.'], ME)).toBe('Bob played Monopoly on ore and took 3.');
        expect(announcement(['Bob has the Longest Road (5).'], ME)).toBe('Bob has the Longest Road (5).');
    });

    it('stays quiet about the rest', () => {
        expect(announcement(['Bob stole a card from Cid.', 'Bob built a road.'], ME)).toBeNull();
        expect(announcement(['Ann played Monopoly on ore and took 3.'], ME)).toBeNull();
        expect(announcement([], ME)).toBeNull();
    });
});
