/**
 * Reminder cards may only open links to sites this app knows: major banks, card issuers, payment apps,
 * utilities, telecoms, insurers and government portals. Scam SMS lean on look-alike addresses, so anything
 * else (short links, other hosts, plain http, links with credentials or odd ports) is never opened from a card.
 */
const TRUSTED_DOMAINS = [
  // Banks and card issuers
  'hdfcbank.com', 'icicibank.com', 'sbi.co.in', 'onlinesbi.sbi', 'sbicard.com', 'axisbank.com', 'kotak.com',
  'kotakbank.com', 'yesbank.in', 'idfcfirstbank.com', 'indusind.com', 'pnbindia.in', 'bankofbaroda.in',
  'bobcard.co.in', 'canarabank.com', 'unionbankofindia.co.in', 'federalbank.co.in', 'rblbank.com', 'aubank.in',
  'hsbc.co.in', 'sc.com', 'citibank.co.in', 'americanexpress.com', 'amex.co.in', 'onecard.in',
  // Payment apps and bill platforms
  'paytm.com', 'phonepe.com', 'pay.google.com', 'amazon.in', 'mobikwik.com', 'freecharge.in', 'cred.club',
  'billdesk.com', 'bharatbillpay.com', 'npci.org.in',
  // Telecom
  'jio.com', 'airtel.in', 'myvi.in', 'bsnl.co.in',
  // Utilities
  'tatapower.com', 'adanielectricity.com', 'bsesdelhi.com', 'mahadiscom.in', 'bescom.co.in', 'tneb.in',
  // Insurance
  'licindia.in', 'hdfclife.com', 'icicilombard.com', 'sbilife.co.in',
  // Government
  'gov.in', 'nic.in',
];

export type BillerLink = { href: string; hostname: string };

/** The link when it is https, has no credentials or port, and its host is a trusted domain or a subdomain of one. */
export function trustedBillerLink(text: string): BillerLink | null {
  const candidate = text.match(/https:\/\/[^\s<>"']+/i)?.[0]?.replace(/[).,;]+$/, '');
  if (!candidate) return null;
  let url: URL;
  try {
    url = new URL(candidate);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:' || url.username || url.password || url.port) return null;
  const host = url.hostname.toLowerCase().replace(/\.$/, '');
  if (!TRUSTED_DOMAINS.some((domain) => host === domain || host.endsWith('.' + domain))) return null;
  return { href: url.href, hostname: host };
}
