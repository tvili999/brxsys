import { Banner, Button, Field, Input, Select } from '@brxsys/ui-kit'
import { useEffect, useState, type FormEvent } from 'react'
import { api, errorMessage } from '../api'
import { reportHeight, tellCore } from '../messages'
import { numberValue, type Image, type InstanceType, type TypeInfo } from './vm'

const DEFAULTS = { cpus: 2, memory: 4, disk: 20 }

/** As the provider API's `valid_name`: the backend (and the core) check it too. */
const NAME = /^[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$/

const TYPE_HINTS: Record<InstanceType, string> = {
  'virtual-machine': 'A machine of its own, with a desktop.',
  container: 'Starts in seconds and runs Docker; with a desktop from the desktop image.',
}

/**
 * The create form (`/create`): step 2 of the environment core's *New environment* modal, in its
 * iframe. The VM or container is made in the background; the core opens its page once it's made
 * the request, where it shows as creating. The modal has its own Cancel, and this form one too for
 * when it's opened on its own.
 */
export function CreateForm() {
  const [types, setTypes] = useState<TypeInfo[] | null>(null)
  const [images, setImages] = useState<Image[] | null>(null)
  const [name, setName] = useState('')
  const [type, setType] = useState<InstanceType>('virtual-machine')
  const [image, setImage] = useState('')
  const [cpus, setCpus] = useState(DEFAULTS.cpus)
  const [memory, setMemory] = useState(DEFAULTS.memory)
  const [disk, setDisk] = useState(DEFAULTS.disk)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(reportHeight, [])
  useEffect(() => {
    api<TypeInfo[]>('types').then(setTypes, (err: unknown) => setError(errorMessage(err)))
    api<Image[]>('images').then(setImages, (err: unknown) => setError(errorMessage(err)))
  }, [])

  const typeInfo = types?.find((info) => info.id === type)
  // The images of the type; the one picked stays if there's a build of it for this type too.
  const typeImages = images?.filter((image) => image.types.includes(type))
  const imageId = typeImages?.some(({ id }) => id === image) ? image : typeImages?.[0]?.id
  const imageNote = typeImages?.find(({ id }) => id === imageId)?.note ?? undefined
  const withDisk = typeInfo?.disk_size ?? true

  const trimmed = name.trim()
  // Only spaces pass the input's `required`, so they get the message too.
  const nameError =
    name !== '' && !NAME.test(trimmed)
      ? 'Up to 63 lowercase letters, digits and dashes, starting with a letter and not ending with a dash.'
      : undefined

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (nameError) return
    setBusy(true)
    setError(null)
    try {
      // Listed (as creating) as soon as this answers, as the core needs before `created`.
      await api('vms', {
        method: 'POST',
        body: {
          name: trimmed,
          type,
          image: imageId,
          cpus,
          memory_gib: memory,
          disk_gib: withDisk ? disk : undefined,
        },
      })
      tellCore({ type: 'brxsys-environment:created', name: trimmed })
    } catch (err) {
      setError(errorMessage(err))
      setBusy(false)
    }
  }

  return (
    <form className="create-form" onSubmit={(event) => void submit(event)}>
      {error && <Banner title="Couldn't create it">{error}</Banner>}
      <Field label="Name" hint={nameError ? undefined : 'Lowercase letters, digits and dashes.'} error={nameError}>
        <Input
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder="dev"
          required
          autoFocus
          autoComplete="off"
          spellCheck={false}
        />
      </Field>
      <Field label="Type" hint={TYPE_HINTS[type]}>
        <Select
          value={type}
          onChange={(event) => setType(event.target.value as InstanceType)}
          disabled={!types}
        >
          {(types ?? [{ id: type, name: 'Virtual machine' }]).map((type) => (
            <option key={type.id} value={type.id}>
              {type.name}
            </option>
          ))}
        </Select>
      </Field>
      <Field label="Image" hint={imageNote}>
        <Select
          value={imageId ?? ''}
          onChange={(event) => setImage(event.target.value)}
          disabled={!typeImages}
        >
          {typeImages?.map((image) => (
            <option key={image.id} value={image.id}>
              {image.name}
            </option>
          ))}
        </Select>
      </Field>
      <div className={withDisk ? 'create-form-resources' : 'create-form-resources create-form-resources--two'}>
        <Field label="CPUs">
          <Input
            type="number"
            min={1}
            max={64}
            value={numberValue(cpus)}
            onChange={(event) => setCpus(event.target.valueAsNumber)}
            required
          />
        </Field>
        <Field label="Memory (GB)">
          <Input
            type="number"
            min={1}
            max={256}
            value={numberValue(memory)}
            onChange={(event) => setMemory(event.target.valueAsNumber)}
            required
          />
        </Field>
        {withDisk && (
          <Field label="Disk (GB)">
            <Input
              type="number"
              min={5}
              max={2048}
              value={numberValue(disk)}
              onChange={(event) => setDisk(event.target.valueAsNumber)}
              required
            />
          </Field>
        )}
      </div>
      {!withDisk && (
        <p className="bx-field-hint create-form-note">
          A container's disk can't be limited on this storage: it uses what it needs of the package's disk.
        </p>
      )}
      <div className="create-form-actions">
        <Button variant="ghost" disabled={busy} onClick={() => tellCore({ type: 'brxsys-environment:cancel' })}>
          Cancel
        </Button>
        <Button variant="primary" type="submit" loading={busy} disabled={!typeImages || !types}>
          Create
        </Button>
      </div>
    </form>
  )
}
