import { SPEC_DOCS } from '#lib/site.js';
import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Specification — schematron',
    description:
      `The normative specification for the schematron crate: ${SPEC_DOCS.length} documents covering the data model, the validation algorithm, the XPath 1.0/2.0/3.0 engine, SVRL, linting, errors, and conformance.`
  };
};
