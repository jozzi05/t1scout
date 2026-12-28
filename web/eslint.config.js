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

const LUCIDE_IMPORTS = {
  group: ['lucide-react', 'lucide-react/*'],
  message: 'Import icons through the catalog Icon component (src/components/Icon/Icon.tsx).',
};
const UPLOT_IMPORTS = {
  group: ['uplot', 'uplot/*'],
  message:
    'uPlot is used only inside src/components/GlucoseChart/: use the catalog chart component.',
};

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

/** Headings and body text use the catalog Heading and Text components. */
const noRawTypography = [
  {
    selector: 'JSXOpeningElement[name.name=/^(h[1-6]|p)$/]',
    message: 'Use the catalog Heading or Text component instead of raw h1–h6 or p.',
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

const testCall =
  ':matches(CallExpression[callee.name=/^(test|it)$/], CallExpression[callee.object.name=/^(test|it)$/], CallExpression[callee.callee.object.name=/^(test|it)$/])';

/**
 * Component specs render the component directly, one test per state, with no loops over catalog
 * states and no branching (docs/process/ui.md).
 */
const specStructure = [
  {
    selector: "MemberExpression[property.name='states']",
    message:
      'Specs render the component directly; *.catalog.tsx states are for the catalog page only (docs/process/ui.md).',
  },
  {
    selector: 'IfStatement, SwitchStatement',
    message: 'No branching in specs or their fixtures: one test per state (docs/process/ui.md).',
  },
  {
    selector:
      'ConditionalExpression:not(JSXAttribute ConditionalExpression, JSXSpreadAttribute ConditionalExpression)',
    message: 'No branching in specs or their fixtures: one test per state (docs/process/ui.md).',
  },
  {
    selector: `${testCall} :matches(ForOfStatement, ForStatement, ForInStatement, WhileStatement, DoWhileStatement)`,
    message: 'No loops in a test: one test per state/case.',
  },
  {
    selector: `:matches(ForOfStatement, ForStatement, ForInStatement, WhileStatement) ${testCall}, CallExpression[callee.property.name=/^(forEach|map|flatMap)$/] ${testCall}`,
    message: 'Do not generate tests in a loop.',
  },
  {
    selector:
      "CallExpression[callee.object.name=/^(test|it|describe)$/][callee.property.name=/^(each|for)$/][arguments.0.type!='ArrayExpression']",
    message: 'test.each only with an inline literal table.',
  },
  {
    selector: "JSXOpeningElement[name.name='button']",
    message: 'Test-only controls use the catalog Button (docs/process/ui.md).',
  },
];

export default defineConfig([
  globalIgnores(['dist', 'coverage', 'test-results', 'src/api/schema.d.ts']),
  // ESLint 10 only warns by default; an unused fixture directive must fail lint.
  { linterOptions: { reportUnusedDisableDirectives: 'error' } },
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
              // Class maps outside *Classes/*ClassNames (or *ClassName) go unchecked.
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
    // Raw headings and paragraphs outside component sources use catalog Heading/Text.
    // Flat config replaces rule options rather than merging them, so re-spread noStyleBypass.
    files: ['src/**/*.tsx'],
    ignores: ['src/components/**/*.tsx', 'src/**/*.test.tsx'],
    rules: {
      'no-restricted-syntax': ['error', ...noStyleBypass, ...noRawTypography],
    },
  },
  {
    files: ['src/components/**/*.catalog.tsx'],
    rules: {
      'no-restricted-syntax': ['error', ...noStyleBypass, ...noRawTypography],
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
        ...noRawTypography,
      ],
    },
  },
  {
    // Flat config replaces rule options rather than merging them, so re-spread the earlier arrays.
    files: ['src/components/**/*.test.tsx', 'src/lint-fixtures/**/*.test.tsx'],
    rules: {
      'no-restricted-syntax': [
        'error',
        ...noStyleBypass,
        ...testIdLocatorsOnly,
        ...noStyleAssertions,
        ...specStructure,
        ...noRawTypography,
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
              'slot',
              'data-testid',
            ],
          },
        },
      ],
    },
  },
  {
    // Decorative UI icons go through the catalog `Icon` component so sizing, stroke and aria-hidden
    // stay uniform and `lucide-react` is imported in one place. uPlot (code and stylesheet) is used only
    // by the catalog chart component (ADR 0004), so pages assemble the chart instead of drawing their own.
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/components/Icon/Icon.tsx'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [LUCIDE_IMPORTS, UPLOT_IMPORTS] }],
    },
  },
  {
    // Inside the chart folder, uPlot is a value import only in the lazily loaded modules, so it never reaches
    // the entry chunk; the other files may import its types.
    files: [
      'src/components/GlucoseChart/**/*.{ts,tsx}',
      'src/lint-fixtures/GlucoseChart/**/*.{ts,tsx}',
    ],
    rules: {
      'no-restricted-imports': ['error', { patterns: [LUCIDE_IMPORTS] }],
      '@typescript-eslint/no-restricted-imports': [
        'error',
        {
          patterns: [
            {
              group: ['uplot', 'uplot/*'],
              allowTypeImports: true,
              message:
                'uPlot is loaded lazily: import it at runtime only in GlucosePlot.tsx and rangeSlider.ts.',
            },
          ],
        },
      ],
    },
  },
  {
    files: [
      'src/components/GlucoseChart/GlucosePlot.tsx',
      'src/components/GlucoseChart/rangeSlider.ts',
    ],
    rules: {
      '@typescript-eslint/no-restricted-imports': 'off',
    },
  },
  {
    files: ['*.js', 'e2e/**/*.js', 'pwa/**/*.js'],
    extends: [js.configs.recommended],
    languageOptions: { globals: globals.node },
  },
  { files: ['pwa/sw.js'], languageOptions: { globals: globals.serviceworker } },
  prettier,
]);
