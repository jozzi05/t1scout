import { page, type Locator } from 'vitest/browser';

import { HOME_LINK } from '../app/links';
import { EmptyStateObject } from '../components/EmptyState/EmptyState.po';
import { HeadingObject } from '../components/Heading/Heading.po';
import { LinkObject } from '../components/Link/Link.po';
import { ComponentObject, type Container } from '../test/component-object';
import { en } from '../test/render';

/** Page object for `NotFoundPage`. */
export class NotFoundPageObject extends ComponentObject {
  readonly heading: HeadingObject;
  readonly state: EmptyStateObject;
  readonly homeLink: LinkObject;

  constructor(root: Locator, scope: Container) {
    super(root);
    this.heading = HeadingObject.find(scope, {
      testId: 'not-found-heading',
      name: en('notFound.title'),
      level: 1,
    });
    this.state = EmptyStateObject.find(scope, { testId: 'not-found-state' });
    this.homeLink = LinkObject.find(scope, {
      testId: 'not-found-home-link',
      name: en('notFound.backHome'),
      href: HOME_LINK.to,
    });
  }

  static find(container: Container = page): NotFoundPageObject {
    return new NotFoundPageObject(container.getByTestId('not-found-state'), container);
  }

  async goHome(): Promise<void> {
    await this.homeLink.press();
  }

  override async expectAccessible(): Promise<void> {
    await this.heading.expectAccessible();
    await this.state.expectAccessible();
    await this.state.expectTitle(en('notFound.stateTitle'));
    await this.state.expectBody(en('notFound.body'));
    await this.homeLink.expectAccessible();
  }
}
