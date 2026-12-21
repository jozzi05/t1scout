import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Pill } from './Pill';
import { PillObject } from './Pill.po';

function SampleIcon() {
  return (
    <svg className="size-4" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor">
      <circle cx="8" cy="8" r="3" />
    </svg>
  );
}

describe('Pill', () => {
  test('neutral: renders neutral pill accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill label={en('catalog.sample.pillLabel')}>{en('catalog.sample.pillValue')}</Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('neutral');
    await pill.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('success: renders success pill accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="success" label={en('catalog.sample.pillSensorLabel')}>
        {en('catalog.sample.pillSensorValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('success');
    await pill.expectText(
      en('catalog.sample.pillSensorLabel'),
      en('catalog.sample.pillSensorValue'),
    );
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('warning: renders warning pill accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="warning" label={en('catalog.sample.pillPumpLabel')}>
        {en('catalog.sample.pillPumpValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('warning');
    await pill.expectText(en('catalog.sample.pillPumpLabel'), en('catalog.sample.pillPumpValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('danger: renders danger pill accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="danger" label={en('catalog.sample.pillPumpLabel')}>
        {en('catalog.sample.pillPumpValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('danger');
    await pill.expectText(en('catalog.sample.pillPumpLabel'), en('catalog.sample.pillPumpValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('value-only: renders value-only pill accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill>{en('catalog.sample.pillValue')}</Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('neutral');
    await pill.expectText(undefined, en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-icon: renders neutral pill with icon accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill label={en('catalog.sample.pillLabel')} icon={<SampleIcon />}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('neutral');
    await pill.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await pill.expectIcon();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-icon-and-tone: renders warning pill with icon accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="warning" label={en('catalog.sample.pillPumpLabel')} icon={<SampleIcon />}>
        {en('catalog.sample.pillPumpValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('warning');
    await pill.expectText(en('catalog.sample.pillPumpLabel'), en('catalog.sample.pillPumpValue'));
    await pill.expectIcon();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('long-label: renders warning pill with long label accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="warning" label={en('catalog.sample.pillLongLabel')}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('warning');
    await pill.expectText(en('catalog.sample.pillLongLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('announces neutral tone with no tone word or mark', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="neutral" label={en('catalog.sample.pillLabel')}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('neutral');
    await pill.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('announces success tone with a word and a hidden mark', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="success" label={en('catalog.sample.pillLabel')}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('success');
    await pill.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('announces warning tone with a word and a hidden mark', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="warning" label={en('catalog.sample.pillLabel')}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('warning');
    await pill.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('announces danger tone with a word and a hidden mark', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="danger" label={en('catalog.sample.pillLabel')}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('danger');
    await pill.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders a custom icon on neutral and alongside a tone mark', async () => {
    const neutral = await renderWithProviders(
      <Pill label={en('catalog.sample.pillLabel')} icon={<SampleIcon />}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );
    const neutralPill = PillObject.find(neutral.locator);
    await neutralPill.expectAccessible();
    await neutralPill.expectTone('neutral');
    await neutralPill.expectIcon();
    await expectNoAxeViolations(neutral.container);

    const toned = await renderWithProviders(
      <Pill tone="success" label={en('catalog.sample.pillSensorLabel')} icon={<SampleIcon />}>
        {en('catalog.sample.pillSensorValue')}
      </Pill>,
    );
    const tonedPill = PillObject.find(toned.locator);
    await tonedPill.expectAccessible();
    await tonedPill.expectTone('success');
    await tonedPill.expectIcon();
    await tonedPill.expectText(
      en('catalog.sample.pillSensorLabel'),
      en('catalog.sample.pillSensorValue'),
    );
    await expectNoAxeViolations(toned.container);
    await screenshot();
  });

  test('wraps a long label without horizontal scroll', async () => {
    const { container, locator } = await renderWithProviders(
      <Pill tone="warning" label={en('catalog.sample.pillLongLabel')}>
        {en('catalog.sample.pillValue')}
      </Pill>,
    );

    const pill = PillObject.find(locator);
    await pill.expectAccessible();
    await pill.expectTone('warning');
    await pill.expectText(en('catalog.sample.pillLongLabel'), en('catalog.sample.pillValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('finds several pills by their test ids', async () => {
    const { container, locator } = await renderWithProviders(
      <div>
        <Pill data-testid="iob-pill" label={en('catalog.sample.pillLabel')}>
          {en('catalog.sample.pillValue')}
        </Pill>
        <Pill data-testid="sensor-pill" tone="success" label={en('catalog.sample.pillSensorLabel')}>
          {en('catalog.sample.pillSensorValue')}
        </Pill>
        <Pill data-testid="pump-pill" tone="danger" label={en('catalog.sample.pillPumpLabel')}>
          {en('catalog.sample.pillPumpValue')}
        </Pill>
      </div>,
    );

    const iob = PillObject.find(locator, { testId: 'iob-pill' });
    const sensor = PillObject.find(locator, { testId: 'sensor-pill' });
    const pump = PillObject.find(locator, { testId: 'pump-pill' });
    await iob.expectAccessible();
    await iob.expectTone('neutral');
    await iob.expectText(en('catalog.sample.pillLabel'), en('catalog.sample.pillValue'));
    await sensor.expectAccessible();
    await sensor.expectTone('success');
    await sensor.expectText(
      en('catalog.sample.pillSensorLabel'),
      en('catalog.sample.pillSensorValue'),
    );
    await pump.expectAccessible();
    await pump.expectTone('danger');
    await pump.expectText(en('catalog.sample.pillPumpLabel'), en('catalog.sample.pillPumpValue'));
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
