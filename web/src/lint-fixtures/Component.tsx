// ESLint fixtures only. Never imported.

// eslint-disable-next-line no-restricted-imports -- fixture: lucide-react outside Icon
import { Check } from 'lucide-react';
// eslint-disable-next-line no-restricted-imports -- fixture: uPlot outside the chart component
import uPlot from 'uplot';
// eslint-disable-next-line no-restricted-imports -- fixture: uPlot stylesheet outside the chart component
import 'uplot/dist/uPlot.min.css';

export const PlotFixture = () => <span data-version={typeof uPlot} />;

export const IconFixture = () => <Check />;

// eslint-disable-next-line i18next/no-literal-string -- fixture: JSX text
export const Greeting = () => <span>Lint fixture marker 107</span>;
export const Slot = () => <span slot="title" />;
// eslint-disable-next-line i18next/no-literal-string -- fixture: accessible name
export const Label = () => <button aria-label="Close" />;
// eslint-disable-next-line i18next/no-literal-string -- fixture: title
export const Title = () => <span title="Close dialog" />;
// eslint-disable-next-line i18next/no-literal-string -- fixture: alternative text
export const Logo = () => <img alt="logo" src="/logo.svg" />;
// eslint-disable-next-line i18next/no-literal-string -- fixture: placeholder
export const Search = () => <input placeholder="Search" />;

// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: palette hue
export const Background = () => <div className="bg-blue-500" />;
// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: palette white
export const Foreground = () => <div className="text-white" />;
// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: radius
export const Radius = () => <div className="rounded-3xl" />;
// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: shadow
export const Shadow = () => <div className="shadow-2xl" />;
// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: text size
export const Size = () => <div className="text-4xl" />;
// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: font weight
export const Weight = () => <div className="font-bold" />;
// eslint-disable-next-line better-tailwindcss/no-unknown-classes -- fixture: a theme variable is not a utility
export const Corner = () => <div className="rounded-corner" />;

// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: padding
export const Padding = () => <div className="p-[7px]" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: hex colour
export const Colour = () => <div className="bg-[#fff]" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: hover value
export const Hover = () => <div className="hover:text-[13px]" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: property
export const Property = () => <div className="[color:red]" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: CSS variable
export const Variable = () => <div className="bg-(--color-primary)" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: component variable shorthand
export const ComponentVariable = () => <div className="rounded-(--button-radius)" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: data brackets
export const Pressed = () => <div className="data-[pressed]:bg-primary" />;
// eslint-disable-next-line better-tailwindcss/no-restricted-classes -- fixture: ARIA brackets
export const Invalid = () => <div className="aria-[invalid=true]:text-danger" />;

export const States = () => (
  <div className="data-pressed:bg-primary data-focus-visible:outline-focus-ring" />
);

// eslint-disable-next-line jsx-a11y-x/alt-text -- fixture: missing alt
export const Chart = () => <img src="/chart.png" />;
// eslint-disable-next-line jsx-a11y-x/click-events-have-key-events, jsx-a11y-x/no-static-element-interactions -- fixture: click-only div
export const Pick = ({ onPick }: { onPick: () => void }) => <div onClick={onPick} />;
// eslint-disable-next-line jsx-a11y-x/anchor-is-valid -- fixture: invalid target
export const Link = ({ label }: { label: string }) => <a href="#">{label}</a>;

// eslint-disable-next-line no-restricted-syntax -- fixture: inline style
export const Inline = () => <div style={{ color: 'red' }} />;
// eslint-disable-next-line no-restricted-syntax -- fixture: raw HTML
export const Raw = () => <div dangerouslySetInnerHTML={{ __html: '<b>x</b>' }} />;
// eslint-disable-next-line no-restricted-syntax -- fixture: raw typography
export const RawTypography = ({ label }: { label: string }) => <p>{label}</p>;
