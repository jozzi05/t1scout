import { Component, type ReactNode } from 'react';

export interface ChartBoundaryProps {
  /** Shown in place of the chart when it fails to load or draw. */
  fallback: ReactNode;
  children: ReactNode;
}

interface ChartBoundaryState {
  failed: boolean;
}

/**
 * Keeps a chart failure (its lazy chunk did not load, or drawing threw) inside the plot area, so the text
 * summary and tables around it stay. React offers error boundaries only as class components. Logs nothing:
 * the error may carry chart data.
 */
export class ChartBoundary extends Component<ChartBoundaryProps, ChartBoundaryState> {
  override state: ChartBoundaryState = { failed: false };

  static getDerivedStateFromError(): ChartBoundaryState {
    return { failed: true };
  }

  override componentDidCatch(): void {
    // Intentionally empty: no console output with possible health data.
  }

  override render(): ReactNode {
    return this.state.failed ? this.props.fallback : this.props.children;
  }
}
