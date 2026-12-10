import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Why schematron — schematron',
    description:
      'Why a pure Rust Schematron implementation: no C toolchain, no FFI, no unsafe, a structurally impossible XXE, and a schema compiled once and validated in parallel.'
  };
};
