import { Banner, Button, Field, Input } from '@brxsys/ui-kit'
import type { LoginViewModel } from './useLogin'

type Props = { login: LoginViewModel; mainButton: boolean; autoFocus: boolean }

export function PasswordLogin({ login, mainButton, autoFocus }: Props) {
  const pending = login.waitingFor === 'password'
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault()
        void login.submitPassword()
      }}
    >
      <Field label="Username">
        <Input
          name="username"
          autoComplete="username"
          required
          autoFocus={autoFocus}
          value={login.username}
          onChange={(event) => login.setUsername(event.target.value)}
        />
      </Field>
      <Field label="Password">
        <Input
          name="password"
          type="password"
          autoComplete="current-password"
          required
          value={login.password}
          onChange={(event) => login.setPassword(event.target.value)}
        />
      </Field>
      {login.passwordError && <Banner title="Couldn't sign in">{login.passwordError}</Banner>}
      <Button
        type="submit"
        variant={mainButton ? 'primary' : 'soft'}
        block
        loading={pending}
        disabled={login.waitingFor !== null}
      >
        {pending ? 'Signing in…' : 'Sign in'}
      </Button>
    </form>
  )
}
