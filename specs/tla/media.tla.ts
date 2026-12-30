type Job = "a" | "b"
let current: Job = "a"
let sent = { a: false, b: false }
let finished = { a: false, b: false }
let stale = false

export function schedule(job: Job) {
  if (job !== current || sent[job]) return
  sent[job] = true
}

export function replaceSkin() {
  if (current !== "a") return
  current = "b"
}

export function receive(job: Job) {
  if (!sent[job] || finished[job]) return
  finished[job] = true
  if (job !== current) return
  stale = job !== current
}

export const onlyCurrentSkinPublishes = () => !stale
