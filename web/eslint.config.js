import js from '@eslint/js';
import prettier from 'eslint-config-prettier';
import betterTailwind from 'eslint-plugin-better-tailwindcss';
import i18next from 'eslint-plugin-i18next';
import jsxA11y from 'eslint-plugin-jsx-a11y-x';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';
import { defineConfig, globalIgnores } from 'eslint/config';
import globals from 'globals';
import tseslint from 'typescript-eslint';

/** Inline styles and raw HTML (see the styling block below). */
const noStyleBypass = [
  {
    selector: 'JSXAttribute[name.name="style"]',
    message: 'No inline styles: use token utilities (or add a token to src/styles.css).',
  },
  {
    selector: 'JSXAttribute[name.name="dangerouslySetInnerHTML"]',
    message: 'No raw HTML: render text through React so it is escaped.',
  },
];

/**
 * Specs find elements by `data-testid` only, then assert role, accessible name and state on them; CSS
 * selectors, text and role queries make tests break on markup or copy changes (docs/adr/0004-frontend-stack.md).
 */
const testIdLocatorsOnly = [
  {
    selector:
      'CallExpression[callee.property.name=/^(querySelector|querySelectorAll|getElementById|getElementsByClassName|getElementsByTagName|getElementsByName|closest|matches)$/]',
    message: 'Find elements with getByTestId, not DOM/CSS queries.',
  },
  {
    selector:
      'CallExpression[callee.property.name=/^(getByRole|getByText|getByLabelText|getByPlaceholder|getByAltText|getByTitle|locator|elementLocator)$/]',
    message:
      'Find elements with getByTestId, then assert role and name on them (toHaveRole, toHaveAccessibleName).',
  },
];

/**
 * Specs, page objects and test helpers check behaviour, never styling (docs/process/review-frontend.md).
 * A no-horizontal-scroll check (reflow, WCAG 1.4.10) is an allowed behaviour assertion.
 */
const noStyleAssertions = [
  {
    selector:
      'CallExpression[callee.property.name=/^(toHaveClass|toHaveStyle|toMatchScreenshot|toMatchSnapshot|toMatchInlineSnapshot|getComputedStyle)$/]',
    message: 'UI tests check behaviour, not styling (docs/process/review-frontend.md).',
  },
  {
    selector: 'CallExpression[callee.name="getComputedStyle"]',
    message: 'UI tests check behaviour, not styling (docs/process/review-frontend.md).',
  },
  {
    selector:
      'CallExpression[callee.property.name=/^(toHaveAttribute|getAttribute|hasAttribute|getAttributeNode)$/][arguments.0.type="Literal"][arguments.0.value=/^(class|style)$/]',
    message: 'UI tests check behaviour, not styling (docs/process/review-frontend.md).',
  },
  {
    selector:
      'CallExpression[callee.property.name=/^(toHaveAttribute|getAttribute|hasAttribute|getAttributeNode)$/][arguments.0.type="TemplateLiteral"][arguments.0.expressions.length=0][arguments.0.quasis.0.value.cooked=/^(class|style)$/]',
    message: 'UI tests check behaviour, not styling (docs/process/review-frontend.md).',
  },
  {
    selector:
      'MemberExpression[property.name=/^(className|classList|style)$/], MemberExpression[computed=true][property.value=/^(className|classList|style)$/]',
    message: 'UI tests check behaviour, not styling (docs/process/review-frontend.md).',
  },
];

/**
 * Specs go through page/component objects instead of calling `getByTestId` directly
 * (docs/process/review-frontend.md). Page objects and test helpers (`src/test/**`) may call it.
 */
const testIdsInPageObjectsOnly = [
  {
    selector: 'CallExpression[callee.property.name="getByTestId"]',
    message:
      'Find elements through a page object (<Name>.po.ts extending web/src/test/component-object.ts).',
  },
  {
    selector: 'CallExpression[callee.computed=true][callee.property.value="getByTestId"]',
    message:
      'Find elements through a page object (<Name>.po.ts extending web/src/test/component-object.ts).',
  },
  {
    selector: 'CallExpression[callee.name="getByTestId"]',
    message:
      'Find elements through a page object (<Name>.po.ts extending web/src/test/component-object.ts).',
  },
];

export default defineConfig([
  globalIgnores(['dist', 'coverage', 'test-results']),
  {
    files: ['**/*.{ts,tsx}'],
    extends: [
      js.configs.recommended,
      tseslint.configs.strictTypeChecked,
      reactHooks.configs.flat.recommended,
      reactRefresh.configs.vite,
    ],
    languageOptions: {
      globals: globals.browser,
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
  },
  {
    // Accessibility of JSX (labels, alt text, valid ARIA, keyboard handlers for click handlers, …), strict
    // set. React Aria Components handle behaviour; this catches what markup gets wrong.
    files: ['src/**/*.tsx'],
    extends: [jsxA11y.configs.strict],
  },
  {
    // Styling only through the theme's tokens (src/styles.css, docs/adr/0004-frontend-stack.md).
    // The theme clears Tailwind's default palette, radius, shadow, font and text scales, so `bg-blue-500`,
    // `rounded-3xl` or `text-4xl` are unknown classes. Arbitrary values (`p-[7px]`, `[color:red]`) and
    // variable shorthands (`bg-(--x)`) bypass the tokens and are restricted. Inline `style` bypasses them
    // too, and `dangerouslySetInnerHTML` would render unsanitised HTML from data; both are banned.
    files: ['src/**/*.{ts,tsx}'],
    extends: [betterTailwind.configs['correctness-error']],
    settings: {
      'better-tailwindcss': {
        entryPoint: 'src/styles.css',
        selectors: {
          extends: [
            {
              kind: 'variable',
              name: '^.*(?:Classes|ClassNames?)$',
              match: [{ type: 'strings' }, { type: 'objectValues' }],
            },
          ],
        },
      },
    },
    rules: {
      'better-tailwindcss/no-restricted-classes': [
        'error',
        {
          restrict: [
            {
              pattern: String.raw`[\[\]]`,
              message: 'Arbitrary values bypass the design tokens: use a token utility.',
            },
            {
              pattern: String.raw`\(--`,
              message: 'CSS variable shorthands bypass the design tokens: use a token utility.',
            },
          ],
        },
      ],
      'no-restricted-syntax': ['error', ...noStyleBypass],
    },
  },
  {
    files: ['src/**/*.test.{ts,tsx}', 'src/**/*.po.ts', 'src/test/**'],
    rules: {
      'no-restricted-syntax': [
        'error',
        ...noStyleBypass,
        ...testIdLocatorsOnly,
        ...noStyleAssertions,
      ],
    },
  },
  {
    files: ['src/**/*.test.{ts,tsx}'],
    ignores: ['src/test/**'],
    rules: {
      'no-restricted-syntax': [
        'error',
        ...noStyleBypass,
        ...testIdLocatorsOnly,
        ...noStyleAssertions,
        ...testIdsInPageObjectsOnly,
      ],
    },
  },
  {
    // Every user-visible string goes through i18n (docs/process/ui.md). `jsx-only` checks JSX text *and*
    // attributes such as aria-label, title, alt and placeholder; non-visible attributes are excluded.
    files: ['src/**/*.tsx'],
    ignores: ['src/**/*.test.tsx', 'src/test/**'],
    plugins: { i18next },
    rules: {
      'i18next/no-literal-string': [
        'error',
        {
          mode: 'jsx-only',
          'jsx-attributes': {
            exclude: [
              'className',
              'type',
              'key',
              'id',
              'role',
              'href',
              'to',
              'lang',
              'data-testid',
            ],
          },
        },
      ],
    },
  },
  {
    files: ['*.js'],
    extends: [js.configs.recommended],
    languageOptions: { globals: globals.node },
  },
  prettier,
]);
