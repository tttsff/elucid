import type { AiProvider } from '../types'

export function wakeWordMatches(text: string, wakeWord: string): boolean {
  const normalize = (value: string) =>
    value.toLowerCase().replace(/[^a-z0-9äöå]+/gi, ' ').trim()
  const phrase = normalize(wakeWord)
  return phrase.length > 0 && normalize(text).includes(phrase)
}

export type VoiceRisk = 'readonly' | 'approval' | 'blocked'

export function classifyVoiceCommand(text: string): VoiceRisk {
  const value = text.toLowerCase()
  if (
    ['.ssh/', '.aws/credentials', '.git-credentials', 'id_rsa', 'keychain'].some(
      (needle) => value.includes(needle),
    ) ||
    ['javascript:', 'file:', 'data:', 'vbscript:'].some((needle) =>
      value.includes(needle),
    ) ||
    ['self-tamper', 'noca.config', 'safetygate'].some((needle) =>
      value.includes(needle),
    )
  ) {
    return 'blocked'
  }
  if (
    [
      'delete', 'remove', 'send', 'submit', 'post', 'publish', 'pay', 'buy',
      'install', 'allow', 'approve', 'confirm', 'restart', 'shutdown',
      'overwrite', 'uninstall', 'transfer', 'withdraw', 'deploy', 'merge',
    ].some((needle) => value.includes(needle))
  ) {
    return 'approval'
  }
  return 'readonly'
}

export function providerLabel(provider: AiProvider): string {
  return `${provider.name} · ${provider.local ? 'local model' : 'paid API'} · ${provider.model}`
}

export function defaultProvider(providers: AiProvider[]): AiProvider | undefined {
  return providers.find((provider) => provider.isDefault) ?? providers[0]
}
