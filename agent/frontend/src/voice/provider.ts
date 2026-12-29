import { listen, type Listening, type SpeechEvent, type SpeechProblem } from '@brxsys/client'
import type { RecognizerModel } from '../api'
import { session } from '../session'
import type { Language, Recognizer, RecognizerEvents } from './recognition'

/** Whether a model knows all the languages of the panel, so there's none to choose. */
export const knowsAll = (languages: readonly string[]) => languages.includes('hu') && languages.includes('en')

/** The speech-to-text provider chosen in the settings: the backend passes the sound on to it. It
 * tells the exact times, and that speech is still being recognized. */
export class ProviderRecognizer implements Recognizer {
  private readonly events: RecognizerEvents
  private readonly model: string
  private readonly anyLanguage: boolean
  private language: Language = 'en'
  private wanted = false
  private paused = false
  private current: Listening | null = null
  /** How many stretches of speech started whose last phrase didn't come yet. */
  private unfinished = 0
  private stopped: (() => void)[] = []

  constructor(events: RecognizerEvents, model: RecognizerModel) {
    this.events = events
    this.model = model.id
    this.anyLanguage = knowsAll(model.languages)
  }

  start = (language: Language) => {
    const same = this.anyLanguage || this.language === language
    this.language = language
    this.paused = false
    this.current?.mute(false)
    const stopping = !this.wanted
    this.wanted = true
    if (!this.current) this.run()
    // It goes on once what was said until now is recognized.
    else if (!same && !stopping) this.current.stop()
  }

  /** The microphone stays open: some browsers would ask the user again each time. */
  pause = async () => {
    this.paused = true
    this.current?.mute(true)
  }

  stop = () => {
    this.wanted = false
    if (!this.current) return Promise.resolve()
    const ended = new Promise<void>((resolve) => this.stopped.push(resolve))
    this.current.stop()
    return ended
  }

  /** What isn't recognized yet is lost: there's no text of it. */
  abort = () => {
    this.wanted = false
    this.current?.abort()
  }

  private run() {
    this.current = listen({
      url: 'api/voice/listen',
      token: session.token,
      start: this.anyLanguage ? { model: this.model } : { model: this.model, language: this.language },
      onEvent: this.onEvent,
      onEnd: this.onEnd,
    })
    this.current.mute(this.paused)
  }

  private onEvent = (event: SpeechEvent) => {
    switch (event.type) {
      case 'ready':
        return this.events.onListening(true)
      case 'speech_started':
        this.setUnfinished(this.unfinished + 1)
        return this.events.onSpeech(true, event.at)
      case 'speech_ended':
        return this.events.onSpeech(false, event.at)
      case 'interim':
        return this.events.onInterim(event.text.trim())
      case 'phrase': {
        const { start, end, took, last } = event
        this.events.onInterim('')
        this.events.onPhrase(event.text.trim(), this.known(), { start, end, took, last })
        if (last) this.setUnfinished(Math.max(0, this.unfinished - 1))
      }
    }
  }

  /** The language it was told to listen for, if it was. What a model says it understood isn't passed on:
   * a single foreign word would pass for the user's language. */
  private known() {
    return this.anyLanguage ? null : this.language
  }

  private setUnfinished(unfinished: number) {
    this.unfinished = unfinished
    this.events.onPending(unfinished > 0)
  }

  private onEnd = (problem: SpeechProblem | null) => {
    this.current = null
    this.events.onInterim('')
    this.setUnfinished(0)
    this.events.onListening(false)
    if (problem && this.wanted) {
      this.wanted = false
      this.events.onProblem(problem.kind, problem.kind === 'provider' ? problem.message : undefined)
    }
    for (const resolve of this.stopped.splice(0)) resolve()
    if (this.wanted) this.run()
  }
}
