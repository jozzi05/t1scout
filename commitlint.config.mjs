import conventional from '@commitlint/config-conventional';

// Dependabot writes the titles and they can exceed 72 characters.
const DEPENDABOT = /^(build|ci)\(deps(-dev)?\): bump \S/;

export default {
  extends: ['@commitlint/config-conventional'],
  parserPreset: {
    parserOpts: {
      // Scopes start with a letter or digit; exactly one space follows the colon.
      headerPattern: /^(\w+)(?:\(([a-zA-Z0-9][a-zA-Z0-9/-]*)\))?!?: (\S.*)$/,
    },
  },
  ignores: [(message) => DEPENDABOT.test(message)],
  rules: {
    'type-enum': [2, 'always', [...conventional.rules['type-enum'][2], 'security']],
    'header-max-length': [2, 'always', 72],
    'scope-case': [2, 'always', 'lower-case'],
  },
};
