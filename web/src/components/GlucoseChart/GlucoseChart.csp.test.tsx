// The chart under the server's Content Security Policy (no inline styles or scripts), in the browser.
// The release CSP smoke test cannot cover it: no page shows the chart yet and the catalog is not built in.
import { describe, expect, onTestFinished, test } from 'vitest';

import { en, renderWithProviders } from '../../test/render';
import { EmptyState } from '../EmptyState/EmptyState';
import { THREE_HOURS_READINGS, THREE_HOURS_START, FIXTURE_END, TREATMENTS } from './fixtures';
import { GlucoseChart } from './GlucoseChart';
import { GlucoseChartObject } from './GlucoseChart.po';

// Kept equal to CONTENT_SECURITY_POLICY in crates/t1scout/src/ui.rs on purpose: a change there must be seen here.
const CSP =
  "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; " +
  "connect-src 'self'; worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'none'; " +
  "form-action 'self'; frame-ancestors 'none'";

const LABEL = 'Glucose over time';

/**
 * Puts the policy on this test file's document and records violations. The chart's code is loaded first:
 * the test server serves modules in ways the release build does not, and only the chart is under test.
 */
async function enforcePolicy(): Promise<string[]> {
  await import('./GlucosePlot');
  const meta = document.createElement('meta');
  meta.httpEquiv = 'Content-Security-Policy';
  meta.content = CSP;
  document.head.append(meta);
  const violations: string[] = [];
  const record = (event: SecurityPolicyViolationEvent) => {
    violations.push(`${event.effectiveDirective} ${event.blockedURI} ${event.sample}`.trim());
  };
  document.addEventListener('securitypolicyviolation', record);
  onTestFinished(() => {
    document.removeEventListener('securitypolicyviolation', record);
  });
  return violations;
}

/** A style attribute the policy must block: proves it is enforced and that earlier reports have arrived. */
function triggerControlViolation() {
  const control = document.createElement('span');
  document.body.append(control);
  control.setAttribute('style', 'outline: 1px solid');
  control.remove();
}

describe('GlucoseChart under the Content Security Policy', () => {
  test('draws, zooms, pans, drags the slider, shows its tooltip and tables without a violation', async () => {
    const violations = await enforcePolicy();
    const { locator } = await renderWithProviders(
      <GlucoseChart
        readings={THREE_HOURS_READINGS}
        treatments={TREATMENTS}
        start={THREE_HOURS_START}
        end={FIXTURE_END}
        unit="mg/dL"
        label={LABEL}
        emptyState={<EmptyState title={en('glucoseChart.noReadingsInWindow')} />}
      />,
    );
    const glucoseChart = GlucoseChartObject.find(locator, { label: LABEL });
    await glucoseChart.hoverPlot();
    await glucoseChart.expectTooltipIncludes(en('glucose.unit.mgdl'));
    await glucoseChart.wheelZoomIn();
    await glucoseChart.dragPlot(200);
    await glucoseChart.dragSliderWindow(-100);
    await glucoseChart.button('zoom-out').press();
    await glucoseChart.treatments().toggle();
    await glucoseChart.treatmentsTable().expectAccessible();
    triggerControlViolation();
    await expect.poll(() => violations.length).toBeGreaterThan(0);
    expect(violations).toEqual(['style-src-attr inline']);
  });
});
