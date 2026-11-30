package app.snipt.telephony

import kotlin.math.abs

/**
 * Wrong-PIN wait that survives a reboot. Only what is left to wait ([State.remaining]) is stored, with the
 * monotonic clock and the wall clock seen at the same moment. A later look counts the elapsed time only when it
 * is trustworthy; otherwise the remaining wait simply starts again from now: never reset to zero, and never
 * longer than the wait that was stored (at most five minutes).
 */
internal object PinBackoff {
    /** Wall-clock drift against the monotonic clock that is still treated as the same boot. */
    const val CLOCK_TOLERANCE_MS = 5_000L

    data class State(val remaining: Long, val elapsed: Long, val wall: Long, val boot: Int)

    /**
     * The state after looking at [nowElapsed] / [nowWall] / [nowBoot]. A reboot is a changed boot count, an
     * uptime below the stored one, or (boot count unavailable, -1) a wall clock that moved by more than the
     * elapsed time, forwards or backwards.
     */
    fun observe(prev: State, nowElapsed: Long, nowWall: Long, nowBoot: Int): State {
        val rebooted = prev.elapsed < 0 || nowElapsed < prev.elapsed ||
            if (nowBoot >= 0) prev.boot != nowBoot
            else abs((nowWall - prev.wall) - (nowElapsed - prev.elapsed)) > CLOCK_TOLERANCE_MS
        val passed = if (rebooted) 0L else nowElapsed - prev.elapsed
        return State((prev.remaining - passed).coerceAtLeast(0L), nowElapsed, nowWall, nowBoot)
    }
}
