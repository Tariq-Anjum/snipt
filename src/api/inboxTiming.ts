const OTP_TAB_WINDOW_MS = 15 * 60_000;

export function otpTabExpires(latestOtpMs: number): number {
  return latestOtpMs > 0 ? latestOtpMs + OTP_TAB_WINDOW_MS : 0;
}
