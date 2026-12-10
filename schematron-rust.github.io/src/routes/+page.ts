import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'schematron — Schematron in pure Rust',
    description:
      'Rule-based XML validation to ISO/IEC 19757-3, in pure Rust: its own XML parser, its own XPath 1.0 engine, and no libxml2, no XSLT processor, no C toolchain, no FFI.'
  };
};
