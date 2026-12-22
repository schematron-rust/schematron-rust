import { CRATE, CRATES_IO, DOCS_RS, LICENSE, MSRV, REPO, SITE, VERSION } from '#lib/site.js';

export type FaqItem = { question: string; answer: string };

/** Serialize a Schema.org JSON-LD object into an inert HTML script data block. */
export function serializeJsonLd(schema: Record<string, unknown>): string {
  const json = JSON.stringify(schema).replace(/</g, '\\u003c');
  return `<script type="application/ld+json">${json}</script>`;
}

/** Entity graph emitted on every prerendered page, derived from `site.ts`. */
export function buildSiteJsonLd({
  pathname,
  title,
  description
}: {
  pathname: string;
  title: string;
  description?: string;
}): Record<string, unknown> {
  const author = {
    '@type': 'Person',
    name: 'Joel Parker Henderson',
    url: 'https://github.com/joelparkerhenderson'
  };
  const pageUrl = `${SITE}${pathname}`;

  return {
    '@context': 'https://schema.org',
    '@graph': [
      {
        '@type': 'WebSite',
        '@id': `${SITE}/#website`,
        url: `${SITE}/`,
        name: CRATE,
        inLanguage: 'en',
        author,
        publisher: author
      },
      {
        '@type': 'SoftwareApplication',
        '@id': `${SITE}/#software`,
        name: CRATE,
        applicationCategory: 'DeveloperApplication',
        operatingSystem: 'Linux, macOS, Windows, WebAssembly',
        softwareVersion: VERSION,
        softwareRequirements: `Rust ${MSRV}+`,
        url: `${SITE}/`,
        downloadUrl: CRATES_IO,
        installUrl: CRATES_IO,
        softwareHelp: `${SITE}/help/`,
        releaseNotes: `${REPO}/blob/main/schematron/CHANGELOG.md`,
        license: LICENSE,
        isAccessibleForFree: true,
        author
      },
      {
        '@type': 'SoftwareSourceCode',
        '@id': `${SITE}/#source`,
        name: 'schematron-rust',
        codeRepository: REPO,
        programmingLanguage: {
          '@type': 'ComputerLanguage',
          name: 'Rust'
        },
        runtimePlatform: `Rust ${MSRV}+`,
        version: VERSION,
        license: LICENSE,
        url: DOCS_RS,
        targetProduct: {
          '@id': `${SITE}/#software`
        }
      },
      {
        '@type': 'WebPage',
        '@id': `${pageUrl}#webpage`,
        url: pageUrl,
        name: title,
        ...(description ? { description } : {}),
        isPartOf: {
          '@id': `${SITE}/#website`
        },
        about: {
          '@id': `${SITE}/#software`
        },
        inLanguage: 'en'
      }
    ]
  };
}

/** Build a Schema.org `FAQPage` graph from question/answer pairs. */
export function buildFaqJsonLd(items: FaqItem[]): Record<string, unknown> {
  return {
    '@context': 'https://schema.org',
    '@type': 'FAQPage',
    mainEntity: items.map((item) => ({
      '@type': 'Question',
      name: item.question,
      acceptedAnswer: {
        '@type': 'Answer',
        text: item.answer
      }
    }))
  };
}

export const HOME_FAQ_ITEMS: FaqItem[] = [
  {
    question: 'Do I need libxml2, Saxon, or a JVM?',
    answer:
      'No. That is the point of the crate. It is pure Rust with no unsafe, so it builds wherever cargo does — including musl static builds, cross-compiles, and WebAssembly.'
  },
  {
    question: 'Is XPath 2.0 or 3.0 supported?',
    answer:
      'Documented subsets of both. XPath 2.0: regular expressions, conditionals, sequences, dates, durations, type operators, for, some, every, and ranges. XPath 3.0: function items, the arrow operator =>, string concatenation ||, the simple map operator !, let, EQNames (Q{uri}local), and the higher-order sequence functions. Everything outside either subset is a hard error naming the construct, never a wrong answer.'
  },
  {
    question: 'My schema runs but finds nothing. What happened?',
    answer:
      'Almost always one of two things: a missing ns prefix, or an earlier rule in the same pattern that claimed the nodes. --lint detects both automatically, and needs no document.'
  },
  {
    question: 'How do I check my schema will work under other processors?',
    answer:
      'schematron -s rules.sch --portability. It reports constructs other Schematron processors treat differently — a let that shadows an outer one, a rule on comment(), a rule\'s @flag — each backed by a divergence established by running both implementations against the same schema.'
  },
  {
    question: 'What is the licence?',
    answer:
      'Your choice of MIT, Apache-2.0, BSD-3-Clause, GPL-2.0-only, GPL-3.0-only, OGL-UK-3.0, or CC-BY-SA-4.0.'
  }
];

export const HELP_FAQ_ITEMS: FaqItem[] = [
  {
    question: 'My assert fires when the document looks fine.',
    answer:
      'assert fires when its test is false; report fires when its test is true. If a check fires on the good document and stays quiet on the bad one, the two are swapped.'
  },
  {
    question: 'not(a = b) and a != b behave differently.',
    answer:
      "Correct, and both are sometimes what you want. Comparing a node-set with = in XPath 1.0 is existential: true if any node compares true. So not(line/@type = 'discount') means \"no line is a discount\", while line/@type != 'discount' means \"some line is not a discount\"."
  },
  {
    question: 'A cross-reference check is slow, or does not work.',
    answer:
      'A cross-reference needs a key. The crate implements key and key() as a documented non-ISO extension — spec/keys/ explains why a cross-reference check needs one, and what the alternative costs.'
  },
  {
    question: 'My schema uses an XPath 2.0 or 3.0 construct and the crate refuses it.',
    answer:
      'By design: outside the implemented subset you get a hard error naming the construct, rather than a plausible wrong answer. spec/xpath2/ and spec/xpath3/ list what is in and what is out for each.'
  },
  {
    question: 'An include over http: fails.',
    answer:
      'The default resolver refuses http: and https:, and the command line tool has no network flag. Vendor the included schema next to the one that includes it, or use the library with your own Resolver.'
  },
  {
    question: 'Turning on --parallel made things slower.',
    answer:
      'Likely, on a small document: the threads cost more than they save. Parallel patterns are a performance switch, not a behaviour switch — the report is identical either way, so measure and keep whichever is faster for your inputs.'
  },
  {
    question: 'A large document runs out of memory, or takes too much of it.',
    answer:
      'Try --stream (or Schema::validate_streaming): it validates one repeating record at a time — the document element\'s direct children, e.g. <order> under <orders> — instead of materialising the whole document. Only for a schema whose rules are local to one record\'s own subtree; anything else (key(), id(), document(), following::, a schema- or phase-scoped <let>, among others) is refused by name rather than silently falling back. See spec/streaming/ for exactly what qualifies.'
  },
  {
    question: 'My schema works here but behaves differently under another processor.',
    answer:
      "Run schematron -s rules.sch --portability. It reports the constructs that are correct here and treated differently by the ISO reference implementation — a let that shadows an outer one, a rule on comment(), a rule's @flag."
  }
];
