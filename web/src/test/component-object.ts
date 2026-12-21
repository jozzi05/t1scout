import { expect } from 'vitest';
import type { Locator } from 'vitest/browser';

type Role = Parameters<ReturnType<typeof expect.element>['toHaveRole']>[0];

/** Where a `find()` looks: the vitest `page`, a render result's `locator`, or any parent `Locator`. */
export type Container = Pick<Locator, 'getByTestId'>;

/**
 * Base class for component and page objects (`<Name>.po.ts`). Scopes all queries to `root` so the
 * same object works wherever the component appears.
 *
 * Subclasses provide `static find(container: Container = page)` (TypeScript cannot enforce static
 * members on abstract classes) and expose perceivable state as `expect*` methods.
 *
 * Names that vary per instance come in as constructor options. Names fixed by the component itself
 * may use `en()` inside the object. Variable text is passed in by the spec.
 */
export abstract class ComponentObject {
  constructor(protected readonly root: Locator) {}

  /** Finds a part inside `root` by its `data-testid`. */
  protected part(testId: string): Locator {
    return this.root.getByTestId(testId);
  }

  /** Asserts the role, accessible name and ARIA state that assistive technology gets. */
  abstract expectAccessible(): Promise<void>;

  /** Asserts a part's text content is exactly `text` (not a substring match). */
  protected async expectPartText(part: Locator, text: string): Promise<void> {
    await expect.poll(async () => (await part.findElement()).textContent).toBe(text);
  }

  /** Asserts a part's role and, when provided, its accessible name. */
  protected async expectPart(part: Locator, role: Role, name?: string): Promise<void> {
    await expect.element(part).toHaveRole(role);
    if (name !== undefined) {
      await expect.element(part).toHaveAccessibleName(name);
    }
  }
}
