import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Worked example — schematron',
    description:
      'One schema, two documents, and the real output: phases, first-matching-rule, diagnostics, flags, and what --explain and --verbose actually print.'
  };
};
