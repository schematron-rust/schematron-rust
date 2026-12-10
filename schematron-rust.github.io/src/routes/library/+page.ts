import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Library — schematron',
    description:
      'Use the schematron crate from Rust: compile a schema once, validate many documents, render SVRL, JSON, or text, and query the report as data.'
  };
};
