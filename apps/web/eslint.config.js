import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';
import svelte from 'eslint-plugin-svelte';
import betterTailwindcss from 'eslint-plugin-better-tailwindcss';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const tailwindEntryPoint = path.join(__dirname, 'src/app.css');

export default tseslint.config(
  {
    ignores: ['dist/**', 'node_modules/**', 'src/lib/types/generated/**'],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  ...svelte.configs['flat/recommended'],
  {
    languageOptions: {
      globals: {
        ...globals.browser,
        ...globals.node,
      },
    },
  },
  {
    files: ['**/*.svelte', '**/*.svelte.ts', '**/*.svelte.js'],
    languageOptions: {
      parserOptions: {
        parser: tseslint.parser,
      },
    },
  },
  {
    plugins: {
      'better-tailwindcss': betterTailwindcss,
    },
    settings: {
      'better-tailwindcss': {
        entryPoint: tailwindEntryPoint,
        detectComponentClasses: true,
      },
    },
    rules: {
      // TypeScript handles undefined identifiers; svelte-check verifies Svelte templates
      'no-undef': 'off',
      '@typescript-eslint/no-unused-vars': [
        'warn',
        { argsIgnorePattern: '^_', varsIgnorePattern: '^_', caughtErrorsIgnorePattern: '^_' },
      ],
      '@typescript-eslint/no-explicit-any': 'off',
      'no-empty': ['error', { allowEmptyCatch: true }],
      'prefer-const': 'warn',
      'no-useless-assignment': 'warn',

      // High-signal Svelte 5 bug-catching rules
      'svelte/infinite-reactive-loop': 'error',
      'svelte/no-at-html-tags': 'error',
      'svelte/require-each-key': 'error',
      'svelte/no-dupe-else-if-blocks': 'error',
      'svelte/no-dupe-style-properties': 'error',
      'svelte/no-dupe-on-directives': 'error',
      'svelte/no-reactive-reassign': 'error',
      'svelte/valid-compile': 'error',
      'svelte/no-immutable-reactive-statements': 'error',
      'svelte/no-dom-manipulating': 'error',
      // Disable noisy / advisory Svelte rules
      'svelte/no-navigation-without-resolve': 'off',
      'svelte/prefer-svelte-reactivity': 'warn',
      'svelte/no-unused-svelte-ignore': 'warn',
      'svelte/no-useless-mustaches': 'warn',

      // Tailwind CSS v4 bug-catching rules (no formatting/ordering churn)
      'better-tailwindcss/no-unknown-classes': [
        'error',
        {
          detectComponentClasses: true,
          ignore: [
            'dark',
            // Global visual viewport hooks in src/app.css.
            '^vv-shell$',
            '^vv-drawer$',
            '^vv-dialog-(center|sheet|modal)$',
            // Global @layer components in src/app.css (also detected via detectComponentClasses)
            'btn',
            'btn-primary',
            'btn-quiet',
            'btn-danger',
            'btn-danger-outline',
            'btn-icon',
            'field',
            'chip',
            'card',
            'kbd',
            'link',
            // Legacy alias tracked for migration to `.field`
            'input',
            // Scoped <style> classes in MarkdownText / ToolTraceGroup / InfoTip
            '^md-',
            '^trace-',
            '^pill-',
            '^info-tip',
            'compact',
            'copied',
            'running',
            'has-error',
            'is-error',
            'clamped',
            'key-error',
            'val-error',
            'below',
            'warn',
          ],
        },
      ],
      'better-tailwindcss/no-conflicting-classes': 'error',
      'better-tailwindcss/no-duplicate-classes': 'warn',
      'better-tailwindcss/no-deprecated-classes': 'warn',
    },
  },
  {
    files: ['src/lib/utils/format.ts'],
    rules: {
      // INVISIBLE_NAME_RE intentionally strips zero-width & variation selector chars
      'no-misleading-character-class': 'off',
    },
  },
  {
    files: ['**/*.svelte'],
    rules: {
      // Svelte 5 `$props()` destructuring always uses `let { ... } = $props()`
      'prefer-const': 'off',
    },
  },
);
