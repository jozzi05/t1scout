import type { ReactNode } from 'react';
import {
  Cell,
  Column,
  Row,
  Table as AriaTable,
  TableBody,
  TableHeader,
  type SortDescriptor,
  type SortDirection,
} from 'react-aria-components';

export type { SortDescriptor, SortDirection };

export interface TableColumn<T> {
  /** Stable key, also used in test ids: `table-column-<id>`, `table-cell-<id>`. */
  id: string;
  /** Caller-translated header text (visible, never icon-only). */
  label: string;
  /** Caller-formatted content (glucose via the shared formatter, dates via TimeAgo/Intl). */
  cell: (item: T) => ReactNode;
  allowsSorting?: boolean;
  /** `'end'` for numbers; default `'start'`. */
  align?: 'start' | 'end';
}

type TableNameProps =
  | { 'aria-label': string; 'aria-labelledby'?: undefined }
  | { 'aria-labelledby': string; 'aria-label'?: undefined };

export type TableProps<T extends { id: string | number }> = TableNameProps & {
  columns: readonly TableColumn<T>[];
  /** Rendered in the given order: the caller sorts. */
  items: readonly T[];
  sortDescriptor?: SortDescriptor;
  onSortChange?: (descriptor: SortDescriptor) => void;
  /** Pass an `EmptyState`; rendered in a single full-width row-header cell, pinned to the visible width when the table scrolls. An empty Table needs a definite width from its parent (block, or a stretching flex/grid item; in a flex row give it `flex-1 min-w-0`). */
  emptyState: ReactNode;
  'data-testid'?: string;
};

const wrapperClasses = 'w-full overflow-x-auto scroll-p-2 p-2';

/** Size containment only while empty: the pinned empty body needs it, a Table with rows must keep its intrinsic width. */
const emptyWrapperClasses = '@container w-full overflow-x-auto scroll-p-2 p-2';

const tableClasses =
  'min-w-full border-separate border-spacing-0 bg-surface-raised text-on-surface data-focus-visible:outline-2 data-focus-visible:-outline-offset-2 data-focus-visible:outline-focus-ring';

const columnClasses =
  'border-b border-border px-2 py-3 text-start text-sm font-semibold text-muted data-allows-sorting:cursor-pointer data-hovered:bg-surface data-focus-visible:outline-2 data-focus-visible:-outline-offset-2 data-focus-visible:outline-focus-ring';

const columnEndClasses =
  'border-b border-border px-2 py-3 text-end text-sm font-semibold text-muted data-allows-sorting:cursor-pointer data-hovered:bg-surface data-focus-visible:outline-2 data-focus-visible:-outline-offset-2 data-focus-visible:outline-focus-ring';

const headerInnerClasses = 'inline-flex items-center gap-1 whitespace-nowrap';
const headerInnerEndClasses = 'inline-flex items-center justify-end gap-1 whitespace-nowrap';

const rowClasses =
  'data-focus-visible:outline-2 data-focus-visible:-outline-offset-2 data-focus-visible:outline-focus-ring';

const cellClasses =
  'border-b border-border px-2 py-2 text-start align-middle text-base whitespace-normal break-normal data-focus-visible:outline-2 data-focus-visible:-outline-offset-2 data-focus-visible:outline-focus-ring';

const cellEndClasses =
  'border-b border-border px-2 py-2 text-end align-middle text-base tabular-nums whitespace-normal break-normal data-focus-visible:outline-2 data-focus-visible:-outline-offset-2 data-focus-visible:outline-focus-ring';

const emptyClasses = 'sticky start-0 w-scrollport';

const sortMarkClasses = 'size-4 shrink-0 fill-current';

function SortMark({ sortDirection }: { sortDirection: SortDirection | undefined }) {
  if (sortDirection === 'ascending') {
    return (
      <svg
        data-testid="table-sort-mark"
        className={sortMarkClasses}
        viewBox="0 0 16 16"
        aria-hidden="true"
        focusable="false"
      >
        <path d="M8 3.5 13 12.5 H3 Z" />
      </svg>
    );
  }

  if (sortDirection === 'descending') {
    return (
      <svg
        data-testid="table-sort-mark"
        className={sortMarkClasses}
        viewBox="0 0 16 16"
        aria-hidden="true"
        focusable="false"
      >
        <path d="M8 12.5 3 3.5 H13 Z" />
      </svg>
    );
  }

  return (
    <svg
      data-testid="table-sort-mark"
      className={sortMarkClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M8 2.5 11.5 7 H4.5 Z" />
      <path d="M8 13.5 4.5 9 H11.5 Z" />
    </svg>
  );
}

/**
 * Sortable data table built on React Aria `Table`. The caller owns sort order, formatting and the
 * accessible name. The first column is the row header. Sorting is controlled: a header press calls
 * `onSortChange` and the caller reorders `items`.
 */
export function Table<T extends { id: string | number }>({
  columns,
  items,
  sortDescriptor,
  onSortChange,
  emptyState,
  'data-testid': testId = 'table',
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
}: TableProps<T>) {
  const rowHeaderId = columns[0]?.id;

  return (
    <div className={items.length === 0 ? emptyWrapperClasses : wrapperClasses}>
      <AriaTable
        {...(ariaLabel !== undefined ? { 'aria-label': ariaLabel } : {})}
        {...(ariaLabelledBy !== undefined ? { 'aria-labelledby': ariaLabelledBy } : {})}
        {...(sortDescriptor !== undefined ? { sortDescriptor } : {})}
        {...(onSortChange !== undefined ? { onSortChange } : {})}
        data-testid={testId}
        className={tableClasses}
      >
        <TableHeader columns={columns}>
          {(column) => (
            <Column
              id={column.id}
              isRowHeader={column.id === rowHeaderId}
              textValue={column.label}
              {...(column.allowsSorting !== undefined
                ? { allowsSorting: column.allowsSorting }
                : {})}
              data-testid={`table-column-${column.id}`}
              className={column.align === 'end' ? columnEndClasses : columnClasses}
            >
              {({ sortDirection, allowsSorting }) => (
                <span
                  className={column.align === 'end' ? headerInnerEndClasses : headerInnerClasses}
                >
                  <span>{column.label}</span>
                  {allowsSorting ? <SortMark sortDirection={sortDirection} /> : null}
                </span>
              )}
            </Column>
          )}
        </TableHeader>
        <TableBody
          items={items}
          renderEmptyState={() => (
            <div data-testid="table-empty" className={emptyClasses}>
              {emptyState}
            </div>
          )}
        >
          {(item) => (
            <Row
              id={item.id}
              columns={columns}
              data-testid={`table-row-${String(item.id)}`}
              className={rowClasses}
            >
              {(column) => (
                <Cell
                  data-testid={`table-cell-${column.id}`}
                  className={column.align === 'end' ? cellEndClasses : cellClasses}
                >
                  {column.cell(item)}
                </Cell>
              )}
            </Row>
          )}
        </TableBody>
      </AriaTable>
    </div>
  );
}
