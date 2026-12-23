import type { PageLoad } from './$types';

// GitHub Pages serves /404.html for a path that does not exist. Without the
// trailing slash this route is written to that file, not to 404/index.html.
export const trailingSlash = 'never';

export const load: PageLoad = () => {
  return {
    title: 'Page not found — schematron',
    description: 'There is no page at this address.',
    notFound: true
  };
};
