import conventional from '@commitlint/config-conventional';

export default {
  extends: ['@commitlint/config-conventional'],
  parserPreset: {
    parserOpts: {
      // Scopes start with a letter or digit; exactly one space follows the colon.
      headerPattern: /^(\w+)(?:\(([a-zA-Z0-9][a-zA-Z0-9/-]*)\))?!?: (\S.*)$/,
    },
  },
  rules: {
    'type-enum': [2, 'always', [...conventional.rules['type-enum'][2], 'security']],
    'header-max-length': [2, 'always', 72],
    'scope-case': [2, 'always', 'lower-case'],
  },
};
