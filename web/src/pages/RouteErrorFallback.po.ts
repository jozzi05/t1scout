import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ErrorStateObject } from '../components/ErrorState/ErrorState.po';
import { HeadingObject } from '../components/Heading/Heading.po';
import { ComponentObject, type Container } from '../test/component-object';
import { en } from '../test/render';

/** Page object for `RouteErrorFallback`. */
export class RouteErrorFallbackObject extends ComponentObject {
  readonly heading: HeadingObject;
  readonly state: ErrorStateObject;

  constructor(root: Locator, scope: Container) {
    super(root);
    this.heading = HeadingObject.find(scope, {
      testId: 'route-error-heading',
      name: en('routeError.title'),
      level: 1,
    });
    this.state = ErrorStateObject.find(scope, { testId: 'route-error-state' });
  }

  static find(container: Container = page): RouteErrorFallbackObject {
    return new RouteErrorFallbackObject(container.getByTestId('route-error-state'), container);
  }

  async retry(): Promise<void> {
    await this.state.retry();
  }

  override async expectAccessible(): Promise<void> {
    await this.heading.expectAccessible();
    await this.state.expectAccessible();
    await this.state.expectTitle(en('routeError.stateTitle'));
    await this.state.expectBody(en('routeError.body'));
    await this.state.expectRetry();
  }

  async expectNoText(forbidden: string): Promise<void> {
    await expect.element(this.root).not.toHaveTextContent(forbidden);
  }
}
