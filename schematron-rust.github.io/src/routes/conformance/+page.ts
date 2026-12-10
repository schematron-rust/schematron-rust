import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Conformance — schematron',
    description:
      'What the schematron crate implements, what it does not, and every measured divergence from the ISO Schematron reference implementation.'
  };
};
