import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'About — schematron',
    description:
      'About the schematron crate: what it is, who maintains it, how it is licensed, and how this site is built.'
  };
};
