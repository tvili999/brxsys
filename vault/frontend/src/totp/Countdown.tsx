const RADIUS = 6
const CIRCUMFERENCE = 2 * Math.PI * RADIUS

export function Countdown({ secondsLeft, period }: { secondsLeft: number; period: number }) {
  const gone = CIRCUMFERENCE * (1 - Math.min(secondsLeft / period, 1))
  return (
    <span className="totp-countdown" role="timer" aria-live="off">
      <svg viewBox="0 0 16 16" aria-hidden>
        <circle className="totp-ring-track" cx="8" cy="8" r={RADIUS} />
        <circle
          className="totp-ring"
          cx="8"
          cy="8"
          r={RADIUS}
          strokeDasharray={CIRCUMFERENCE}
          strokeDashoffset={gone}
          transform="rotate(-90 8 8)"
        />
      </svg>
      <span aria-hidden>{secondsLeft} s</span>
      <span className="bx-visually-hidden">{secondsLeft} {secondsLeft === 1 ? 'second' : 'seconds'} left</span>
    </span>
  )
}
