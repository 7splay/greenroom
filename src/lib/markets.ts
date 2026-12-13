export type StoreMarketOption = {
  code: string;
  label: string;
};

/** Xbox Store / Game Pass markets supported by `gamepass.rs`. */
export const STORE_MARKETS: readonly StoreMarketOption[] = [
  { code: "US", label: "United States" },
  { code: "GB", label: "United Kingdom" },
  { code: "CA", label: "Canada" },
  { code: "AU", label: "Australia" },
  { code: "NZ", label: "New Zealand" },
  { code: "IE", label: "Ireland" },
  { code: "DE", label: "Germany" },
  { code: "AT", label: "Austria" },
  { code: "CH", label: "Switzerland" },
  { code: "FR", label: "France" },
  { code: "ES", label: "Spain" },
  { code: "MX", label: "Mexico" },
  { code: "AR", label: "Argentina" },
  { code: "IT", label: "Italy" },
  { code: "NL", label: "Netherlands" },
  { code: "BE", label: "Belgium" },
  { code: "PL", label: "Poland" },
  { code: "PT", label: "Portugal" },
  { code: "BR", label: "Brazil" },
  { code: "SE", label: "Sweden" },
  { code: "NO", label: "Norway" },
  { code: "DK", label: "Denmark" },
  { code: "FI", label: "Finland" },
  { code: "CZ", label: "Czechia" },
  { code: "JP", label: "Japan" },
  { code: "KR", label: "South Korea" },
  { code: "TW", label: "Taiwan" },
  { code: "HK", label: "Hong Kong" },
  { code: "SG", label: "Singapore" },
  { code: "TR", label: "Turkey" },
  { code: "UA", label: "Ukraine" },
  { code: "ZA", label: "South Africa" },
  { code: "IN", label: "India" },
  { code: "SA", label: "Saudi Arabia" },
  { code: "AE", label: "United Arab Emirates" },
];

export function marketLabel(code: string): string {
  const upper = code.trim().toUpperCase();
  const match = STORE_MARKETS.find((m) => m.code === upper);
  return match ? `${match.label} (${match.code})` : upper;
}
