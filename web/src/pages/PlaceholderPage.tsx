import { Heading } from '../components/Heading/Heading';
import { Text } from '../components/Text/Text';

export interface PlaceholderPageProps {
  'data-testid': string;
  title: string;
  body: string;
}

/** Placeholder screen assembling catalog `Heading` and `Text` until real feature content lands. */
export function PlaceholderPage({ 'data-testid': testId, title, body }: PlaceholderPageProps) {
  return (
    <>
      <Heading level={1} data-testid={testId}>
        {title}
      </Heading>
      <Text variant="muted" data-testid={`${testId}-body`}>
        {body}
      </Text>
    </>
  );
}
