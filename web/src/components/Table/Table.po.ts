import { expect } from 'vitest';
import { page, userEvent, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { EmptyStateObject } from '../EmptyState/EmptyState.po';

export interface TableFindOptions {
  testId?: string;
  name: string;
  rowHeaderColumnId: string;
}

export type TableSortState = 'ascending' | 'descending' | 'none' | 'absent';

export class TableColumnObject extends ComponentObject {
  async pressSort(): Promise<void> {
    await this.root.click();
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('columnheader');
  }

  async expectName(name: string): Promise<void> {
    await this.expectPart(this.root, 'columnheader', name);
  }

  async expectSort(state: TableSortState): Promise<void> {
    if (state === 'absent') {
      await expect.element(this.root).not.toHaveAttribute('aria-sort');
      return;
    }
    await expect.element(this.root).toHaveAttribute('aria-sort', state);
  }

  async expectSortMark(): Promise<void> {
    const mark = this.part('table-sort-mark');
    await expect.element(mark).toBeInTheDocument();
    await expect.element(mark).toHaveAttribute('aria-hidden', 'true');
  }

  async expectNoSortMark(): Promise<void> {
    await expect.element(this.part('table-sort-mark')).not.toBeInTheDocument();
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }
}

export class TableObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly name: string,
    private readonly rowHeaderColumnId: string,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'table', name, rowHeaderColumnId }: TableFindOptions,
  ) {
    return new TableObject(container.getByTestId(testId), name, rowHeaderColumnId);
  }

  column(id: string): TableColumnObject {
    return new TableColumnObject(this.part(`table-column-${id}`));
  }

  async tab(): Promise<void> {
    await userEvent.tab();
  }

  async pressKey(key: string): Promise<void> {
    await userEvent.keyboard(key);
  }

  async expectAccessible(name: string = this.name): Promise<void> {
    await this.expectPart(this.root, 'grid', name);
  }

  async expectSortDescription(label: string, direction: 'ascending' | 'descending'): Promise<void> {
    const description =
      direction === 'ascending'
        ? `sorted by column ${label} in ascending order`
        : `sorted by column ${label} in descending order`;
    await expect.element(this.root).toHaveAccessibleDescription(description);
  }

  async expectRowOrder(ids: readonly (string | number)[]): Promise<void> {
    const [first, ...rest] = ids;
    if (first === undefined) {
      throw new Error('expectRowOrder needs at least one id');
    }
    let previous = await this.row(first).findElement();
    for (const id of rest) {
      const next = await this.row(id).findElement();
      expect(
        previous.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING,
        `row ${String(id)} should come after the previous row`,
      ).toBeTruthy();
      previous = next;
    }
  }

  async expectCellText(rowId: string | number, columnId: string, text: string): Promise<void> {
    await this.expectPartText(this.cell(rowId, columnId), text);
  }

  async expectRowHeader(rowId: string | number, text: string): Promise<void> {
    const header = this.cell(rowId, this.rowHeaderColumnId);
    await this.expectPart(header, 'rowheader');
    await this.expectPartText(header, text);
  }

  async expectCellRole(
    rowId: string | number,
    columnId: string,
    role: 'rowheader' | 'gridcell',
  ): Promise<void> {
    await this.expectPart(this.cell(rowId, columnId), role);
  }

  emptyState(): EmptyStateObject {
    return EmptyStateObject.find(this.root);
  }

  async expectEmptyRow(): Promise<void> {
    const cell = (await this.part('table-empty').findElement()).parentElement;
    if (cell === null) {
      throw new Error('table-empty should be rendered inside a table cell');
    }
    await expect.element(cell).toHaveRole('rowheader');
  }

  async expectHeaderFocused(id: string): Promise<void> {
    await this.column(id).expectFocused();
  }

  async expectRowFocused(id: string | number): Promise<void> {
    await expect.element(this.row(id)).toHaveFocus();
  }

  async expectCellFocused(rowId: string | number, columnId: string): Promise<void> {
    await expect.element(this.cell(rowId, columnId)).toHaveFocus();
  }

  async expectCellInViewport(rowId: string | number, columnId: string): Promise<void> {
    await expect.element(this.cell(rowId, columnId)).toBeInViewport();
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }

  private row(id: string | number): Locator {
    return this.part(`table-row-${String(id)}`);
  }

  private cell(rowId: string | number, columnId: string): Locator {
    return this.row(rowId).getByTestId(`table-cell-${columnId}`);
  }
}
