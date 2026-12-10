import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Help — schematron',
    description:
      'Diagnose a Schematron schema that does nothing, understand assert versus report, XPath 1.0 node-set comparison, and where to ask for help.'
  };
};
