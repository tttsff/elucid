import { describe, it, test, expect } from 'vitest';

describe('scan suite', () => {
  it('first scan test', () => {
    expect(1).toBe(1);
  });

  describe("nested", () => {
    it(`second scan test`, () => {
      expect(2).toBe(2);
    });
  });

  it.each([1, 2])('parameterized %i', (n) => {
    expect(n).toBeGreaterThan(0);
  });
});

test('top level test', () => {
  expect(true).toBe(true);
});
