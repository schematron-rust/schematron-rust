import type { PageLoad } from './$types';

export const load: PageLoad = () => {
  return {
    title: 'Command line — schematron',
    description:
      'The schematron command line tool: every option, every exit code, text and SVRL and JSON output, and the flags that diagnose a schema that does nothing.'
  };
};
