import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Reports — schematron',
    description:
      'One validation run, three renderings: SVRL for other Schematron tooling, JSON that keeps the tree structure, and text for a person. Plus reading SVRL back.'
  };
};
