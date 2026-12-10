import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Roadmap — schematron',
    description:
      'What the schematron crate has shipped, what is next and why it is ordered that way, what was examined and abandoned, and what is not planned.'
  };
};
