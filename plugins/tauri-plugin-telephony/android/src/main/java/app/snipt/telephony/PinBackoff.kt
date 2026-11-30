package app.snipt.telephony

internal object PinBackoff {
    const val MAX_WAIT_MS = 300_000L
    data class State(val remaining: Long, val elapsed: Long, val boot: Int, val process: String)

    // BOOT_COUNT is authoritative when present. Without it, only a continuing process proves the same boot.
    fun observe(prev: State, nowElapsed: Long, nowBoot: Int, process: String): State {
        val sameBoot = if (prev.boot >= 0 && nowBoot >= 0) prev.boot == nowBoot
            else prev.process == process
        val passed = if (sameBoot && prev.elapsed in 0..nowElapsed) nowElapsed - prev.elapsed else 0L
        return State((prev.remaining - passed).coerceIn(0L, MAX_WAIT_MS), nowElapsed, nowBoot, process)
    }

    // The last wall-clock deadline is untrusted. Carry forward the full recorded delay once.
    fun legacyWait(delay: Long, baseElapsed: Long, nextElapsed: Long, attempts: Int): Long {
        val elapsedDelay = if (baseElapsed >= 0L && nextElapsed >= baseElapsed) nextElapsed - baseElapsed else 0L
        val fallback = if (attempts < 3) 0L else 1_000L shl (attempts.coerceAtMost(20) - 3)
        return maxOf(delay, elapsedDelay, fallback).coerceIn(0L, MAX_WAIT_MS)
    }
}
