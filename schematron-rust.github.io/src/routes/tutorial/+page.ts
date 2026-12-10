import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Tutorial — schematron',
    description:
      'Write your first Schematron schema: assert and report, first-matching-rule, namespaces, variables, diagnostics, phases, and the two ways a schema silently does nothing.'
  };
};
