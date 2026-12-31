import { useState, type ReactNode } from 'react'
import {
  Avatar,
  Banner,
  Brand,
  Breadcrumbs,
  Button,
  Card,
  CardHeader,
  Checkbox,
  Chip,
  ChipGroup,
  Code,
  CodeBlock,
  Container,
  CopyField,
  DescriptionList,
  EmptyState,
  Field,
  FileDrop,
  IconButton,
  IconCircle,
  Inset,
  Input,
  LinkButton,
  List,
  ListItem,
  Meter,
  Modal,
  Nav,
  NavItem,
  PageHeader,
  Pill,
  Radio,
  Row,
  Select,
  Slider,
  Stack,
  Stat,
  Steps,
  Table,
  Toggle,
  useTheme,
  useToast,
} from '../src'
import {
  Box,
  Check,
  Clock,
  Copy,
  Ellipsis,
  File,
  Plus,
  RefreshCw,
  Search,
  Sparkle,
  Square,
  Sun,
  Moon,
  Trash2,
  Upload,
} from '../src/icons'

const COLOURS = [
  'bg',
  'surface',
  'surface-2',
  'surface-3',
  'line',
  'text',
  'text-2',
  'text-3',
  'accent',
  'accent-soft',
  'blue',
  'peach',
  'green',
  'rose',
]

function Section({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section className="demo-section">
      <div className="demo-section-header">
        <h2 className="bx-h2">{title}</h2>
        {note && <span className="bx-small bx-faint">{note}</span>}
      </div>
      {children}
    </section>
  )
}

// globalThis: the lucide `File` icon shadows the DOM class in this module.
const SAMPLE_FILE = new globalThis.File(['x'.repeat(1_900_000)], 'notes-v4.brx')

export function Gallery() {
  const [theme, setTheme] = useTheme()
  const toast = useToast()
  const [modalOpen, setModalOpen] = useState(false)
  const [longModalOpen, setLongModalOpen] = useState(false)
  const [filter, setFilter] = useState('all')
  const [view, setView] = useState('chat')
  const [toggles, setToggles] = useState({ a: true, b: false })
  const [checks, setChecks] = useState({ a: true, b: false })
  const [keep, setKeep] = useState('week')
  const [memory, setMemory] = useState(4)
  const [file, setFile] = useState<File | null>(null)

  return (
    <Container className="demo">
      <header className="demo-topbar">
        <Brand>brxsys</Brand>
        <Nav>
          <NavItem active>Dashboard</NavItem>
          <NavItem>Packages</NavItem>
        </Nav>
        <div className="demo-topbar-end">
          <Pill tone="green" dot>
            All packages healthy
          </Pill>
          <IconButton
            variant="ghost"
            label={theme === 'dark' ? 'Light theme' : 'Dark theme'}
            icon={theme === 'dark' ? <Sun /> : <Moon />}
            onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
          />
          <Avatar name="Anna" shape="circle" size={32} tone="accent" />
        </div>
      </header>

      <PageHeader
        title="UI kit"
        description={
          <>
            <strong>One look for the runtime and every package.</strong>Tokens, components and states. Light and
            dark.
          </>
        }
        breadcrumbs={<Breadcrumbs items={[{ label: 'brxsys', href: '#' }, { label: 'UI kit' }]} />}
      />

      <Section title="Colour" note="CSS variables; data-theme on <html> switches light and dark.">
        <div className="demo-swatches">
          {COLOURS.map((name) => (
            <div className="demo-swatch" key={name}>
              <div className="demo-swatch-chip" style={{ background: `var(--bx-${name})` }} />
              <span>{name}</span>
            </div>
          ))}
        </div>
        <div className="demo-wrap">
          <span className="bx-small bx-muted">Colour only carries status:</span>
          <Pill tone="blue">blue working</Pill>
          <Pill tone="peach">peach your turn</Pill>
          <Pill tone="green">green healthy</Pill>
          <Pill tone="rose">rose needs a look</Pill>
        </div>
      </Section>

      <Section title="Type" note="DM Sans. Mono for routes, tokens and code.">
        <div className="demo-two">
          <Stack gap={3}>
            <h1 className="bx-h1">Heading 1</h1>
            <h2 className="bx-h2">Heading 2 section</h2>
            <h3 className="bx-h3">Heading 3 card title</h3>
            <p className="bx-lead">Lead the line under a page title</p>
            <p>Body the default text</p>
            <p className="bx-small bx-muted">Small secondary text</p>
            <p className="bx-caption">Caption meta and timestamps</p>
          </Stack>
          <Stack gap={2}>
            <span className="bx-mono">/pkg/notes/</span>
            <span className="bx-mono">bxp_8k2Qm7x1…</span>
            <span className="bx-small bx-muted">Radius cards 18, controls 12, pills 999</span>
            <span className="bx-small bx-muted">Spacing 4 · 8 · 12 · 16 · 22 · 28</span>
            <span className="bx-small bx-muted">
              Inline <Code>code</Code> in text
            </span>
          </Stack>
        </div>
      </Section>

      <Section title="Buttons">
        <div className="demo-wrap">
          <Button>Default</Button>
          <Button variant="primary" icon={<Plus />}>
            Primary
          </Button>
          <Button variant="soft" icon={<RefreshCw />}>
            Soft
          </Button>
          <Button variant="ghost">Ghost</Button>
          <Button variant="soft-danger" icon={<Trash2 />}>
            Soft danger
          </Button>
          <Button variant="danger" icon={<Trash2 />}>
            Danger
          </Button>
          <Button variant="success" icon={<Check />}>
            Done
          </Button>
          <Button variant="primary" disabled>
            Disabled
          </Button>
          <Button variant="primary" loading>
            Installing…
          </Button>
        </div>
        <div className="demo-wrap">
          <Button size="sm">Small</Button>
          <Button size="sm" variant="primary" icon={<Upload />}>
            Small primary
          </Button>
          <Button size="sm" variant="soft" icon={<Copy />}>
            Small soft
          </Button>
          <Button size="sm">Roll back</Button>
          <IconButton label="Settings" icon={<Sun />} />
          <IconButton label="More" icon={<Ellipsis />} />
          <IconButton label="Delete" icon={<Trash2 />} />
          <IconButton label="Search" icon={<Search />} />
          <IconButton label="Delete" variant="danger" icon={<Trash2 />} />
          <IconButton label="Send" variant="primary" size="sm" icon={<Plus />} />
          <LinkButton>Replace</LinkButton>
        </div>
      </Section>

      <Section title="Status, chips and tabs">
        <div className="demo-wrap">
          <Pill tone="green" dot>
            Running
          </Pill>
          <Pill tone="blue" dot>
            Updating
          </Pill>
          <Pill tone="peach" dot>
            Needs you
          </Pill>
          <Pill tone="rose" dot>
            Crashed
          </Pill>
          <Pill dot>Stopped</Pill>
          <Pill>v4</Pill>
          <Pill tone="accent">You</Pill>
        </div>
        <div className="demo-wrap">
          <ChipGroup aria-label="Filter">
            {[
              ['all', 'All', 6],
              ['running', 'Running', 4],
              ['stopped', 'Stopped', 1],
            ].map(([key, label, count]) => (
              <Chip key={key} count={count} selected={filter === key} onClick={() => setFilter(String(key))}>
                {label}
              </Chip>
            ))}
          </ChipGroup>
          <ChipGroup aria-label="Views">
            <Chip size="md" icon={<Sparkle />} selected={view === 'chat'} onClick={() => setView('chat')}>
              Chat
            </Chip>
            <Chip size="md" icon={<File />} selected={view === 'notes'} onClick={() => setView('notes')}>
              Notes
            </Chip>
            <Chip size="md" icon={<Clock />} disabled>
              Soon
            </Chip>
          </ChipGroup>
          {['ai-harness', 'notes', 'cron', 'metrics', 'reports', 'backup-mirror'].map((name) => (
            <Avatar key={name} name={name} />
          ))}
        </div>
        <Nav orientation="vertical" aria-label="Sections" className="demo-side-nav">
          <NavItem icon={<Box />} active>
            Packages
          </NavItem>
          <NavItem icon={<Clock />}>Backups</NavItem>
          <NavItem icon={<Sparkle />}>Dev tunnels</NavItem>
        </Nav>
      </Section>

      <Section title="Forms">
        <div className="demo-grid">
          <Field label="Default">
            <Input placeholder="Username" defaultValue="carla" />
          </Field>
          <Field label="Mono">
            <Input mono defaultValue="http://192.0.2.10:3000" />
          </Field>
          <Field label="With icon">
            <Input icon={<Search />} placeholder="Search packages" />
          </Field>
          <Field label="Secret" hint="Copying copies the full value.">
            <CopyField value="bxp_8k2Qm7x1Rt93vZcL0bNe3f9a" masked onCopied={() => toast({ message: 'Copied' })} />
          </Field>
          <Field label="Select">
            <Select defaultValue="30">
              <option value="30">Every 30 minutes</option>
              <option value="60">Every hour</option>
            </Select>
          </Field>
          <Field label="Error" error="The runtime can't reach this address.">
            <Input mono invalid defaultValue="http://nowhere" />
          </Field>
          <Field label="Disabled">
            <Input disabled placeholder="notes" />
          </Field>
          <Field label="Raised">
            <Input variant="raised" icon={<Search />} placeholder="Search packages" />
          </Field>
        </div>
        <div className="demo-grid">
          <FileDrop file={file} onFileChange={setFile} label="Choose a .brx package" />
          <FileDrop
            file={SAMPLE_FILE}
            onFileChange={() => toast({ message: 'Replace picked a file' })}
          />
        </div>
        <div className="demo-grid">
          <Toggle
            label="Snapshot before every deploy"
            description="Always a point just before a change."
            checked={toggles.a}
            onChange={(event) => setToggles({ ...toggles, a: event.target.checked })}
          />
          <Toggle
            label="Keep one snapshot per day"
            description="In addition to the latest ones."
            checked={toggles.b}
            onChange={(event) => setToggles({ ...toggles, b: event.target.checked })}
          />
          <Checkbox
            label="Also delete its data (14 MB)"
            description="Leave this off to keep /data for a later reinstall."
            checked={checks.a}
            onChange={(event) => setChecks({ ...checks, a: event.target.checked })}
          />
          <Row gap={3}>
            <Toggle aria-label="Bare toggle" defaultChecked />
            <Checkbox aria-label="Bare checkbox" checked={checks.b} onChange={(e) => setChecks({ ...checks, b: e.target.checked })} />
          </Row>
        </div>
        <div className="demo-grid">
          <Stack role="radiogroup" aria-label="Keep snapshots for">
            <Radio
              name="keep"
              label="A week"
              description="Enough to undo a bad update."
              checked={keep === 'week'}
              onChange={() => setKeep('week')}
            />
            <Radio
              name="keep"
              label="A month"
              description="Takes about four times the space."
              checked={keep === 'month'}
              onChange={() => setKeep('month')}
            />
            <Radio name="keep" label="Forever" description="There isn't enough space." disabled />
          </Stack>
          <Stack>
            <Slider
              label="Memory"
              description="The package restarts when it needs more."
              showValue
              formatValue={(value) => `${value} GB`}
              min={1}
              max={16}
              value={memory}
              onChange={(event) => setMemory(event.target.valueAsNumber)}
            />
            <Slider label="Processor" description="The host has only one." showValue min={1} max={4} defaultValue={2} disabled />
          </Stack>
          <Stack>
            <Row gap={3} role="radiogroup" aria-label="Bare radio buttons">
              <Radio name="bare" aria-label="First" defaultChecked />
              <Radio name="bare" aria-label="Second" />
            </Row>
            <Slider aria-label="Bare slider" />
            <Field label="In a field">
              <Slider showValue min={0} max={1} step={0.05} defaultValue={0.25} />
            </Field>
          </Stack>
        </div>
      </Section>

      <Section title="Cards and lists">
        <div className="demo-grid">
          <Card>
            <CardHeader title="Card" description="White surface, radius 18, soft warm shadow." />
          </Card>
          <Card variant="flat">
            <CardHeader title="Flat card" description="Surface 2, no shadow. For less important groups." />
          </Card>
          <Card>
            <Stat label="Restarts" value="0" detail="in the last 24 h">
              <Meter value={0.45} label="Usage" />
            </Stat>
          </Card>
          <Card>
            <Stat label="Health check" value="OK" detail="4 seconds ago" tone="green" />
          </Card>
        </div>
        <div className="demo-two">
          <Card>
            <CardHeader
              title="Versions"
              actions={<LinkButton>All versions</LinkButton>}
            />
            <List>
              <ListItem
                leading={
                  <IconCircle tone="green">
                    <Check />
                  </IconCircle>
                }
                title={
                  <>
                    v4 <span className="bx-small" style={{ color: 'var(--bx-green)', fontWeight: 500 }}>Running now</span>
                  </>
                }
                description="12 min ago · by ai-harness"
              />
              <ListItem
                leading={
                  <IconCircle>
                    <Clock />
                  </IconCircle>
                }
                title="v3"
                description="2 h ago · by ai-harness"
                actions={<Button size="sm">Roll back</Button>}
              />
              <ListItem
                leading={<Avatar name="reports" size={36} />}
                title="reports"
                description={<span className="bx-mono">http://192.0.2.10:4100</span>}
                meta="used 3 days ago"
                actions={
                  <>
                    <Pill tone="rose" dot>
                      Unreachable
                    </Pill>
                    <IconButton label="Remove" variant="danger" size="sm" icon={<Trash2 />} />
                  </>
                }
              />
            </List>
          </Card>
          <Card>
            <CardHeader title="Connection" />
            <DescriptionList
              items={[
                { label: 'Route', value: '/pkg/notes/', mono: true },
                { label: 'Address', value: 'notes:3000', mono: true },
                { label: 'Version', value: '4.0.0' },
                { label: 'Data folder', value: '14 MB' },
              ]}
            />
          </Card>
        </div>
        <div className="demo-two">
          <Card>
            <CardHeader title="Snapshots" actions={<Button size="sm" icon={<Clock />}>Restore everything</Button>} />
            <Table>
              <thead>
                <tr>
                  <th>Package</th>
                  <th>Taken</th>
                  <th>Size</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {[
                  ['ai-harness', 'today 18:00', '212 MB'],
                  ['notes', 'today 17:30', '14 MB'],
                  ['cron', 'today 18:00', '2 MB'],
                ].map(([name, taken, size]) => (
                  <tr key={name + taken}>
                    <td className="bx-table-strong">
                      <Row gap={2}>
                        <Avatar name={name} size={28} />
                        {name}
                      </Row>
                    </td>
                    <td>{taken}</td>
                    <td>{size}</td>
                    <td className="bx-table-end">
                      <Button size="sm">Restore</Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </Card>
          <Card>
            <CardHeader title="Installing notes" />
            <Steps
              items={[
                { title: 'Unpack the zip', description: 'Into /data/pkg/notes', status: 'done' },
                { title: 'Check the manifest', description: 'Name, port, version', status: 'done' },
                { title: 'Start the container', description: 'On the package network', status: 'active' },
                { title: 'Switch the route', description: 'The old version stops after', status: 'pending' },
              ]}
            />
          </Card>
        </div>
        <div className="demo-two">
          <Card>
            <CardHeader icon={<IconCircle tone="accent">1</IconCircle>} title="Upload" />
            <Inset>
              <Row gap={3}>
                <IconCircle tone="accent">
                  <File />
                </IconCircle>
                <Stack gap={1} style={{ flex: 1 }}>
                  <strong>notes-v4.zip</strong>
                  <span className="bx-caption">1.8 MB · 3 files</span>
                </Stack>
                <LinkButton>Replace</LinkButton>
              </Row>
            </Inset>
          </Card>
          <Card>
            <CardHeader title="What happens next" />
            <Steps items={[{ title: 'Unpack the zip' }, { title: 'Start the container' }]} />
          </Card>
        </div>
      </Section>

      <Section title="Feedback">
        <div className="demo-grid">
          <Card>
            <CardHeader
              title="Modal"
              description="Escape or a backdrop click closes it. A bottom sheet on phones; a long body scrolls."
            />
            <div className="demo-wrap">
              <Button variant="soft-danger" icon={<Trash2 />} onClick={() => setModalOpen(true)}>
                Uninstall…
              </Button>
              <Button onClick={() => setLongModalOpen(true)}>Long modal</Button>
              <Button
                onClick={() =>
                  toast({
                    message: 'Deployed notes v4',
                    action: { label: 'Undo', onClick: () => toast({ message: 'Rolled back', tone: 'blue' }) },
                  })
                }
              >
                Show toast
              </Button>
            </div>
          </Card>
          <Banner title="reports needs a look">It crashed 3 times in 10 minutes.</Banner>
          <Banner tone="blue" title="Updating notes" icon={<RefreshCw />}>
            The old version answers until the new one is healthy.
          </Banner>
          <EmptyState
            icon={<Box />}
            title="No packages yet"
            description="Install one, or ask the agent to build it."
            action={
              <Button size="sm" variant="primary" icon={<Plus />}>
                Install package
              </Button>
            }
          />
        </div>
        <Modal
          open={modalOpen}
          onClose={() => setModalOpen(false)}
          tone="rose"
          icon={<Trash2 />}
          title="Uninstall notes?"
          description="This can't be undone from here."
          actions={
            <>
              <Button onClick={() => setModalOpen(false)}>Cancel</Button>
              <Button variant="danger" icon={<Trash2 />} onClick={() => setModalOpen(false)}>
                Uninstall
              </Button>
            </>
          }
        >
          <Stack gap={4}>
            <p>The container stops and /pkg/notes/ stops answering. Its 3 snapshots are removed.</p>
            <Inset>
              <Checkbox
                label="Also delete its data (14 MB)"
                description="Leave this off to keep /data for a later reinstall."
                defaultChecked
              />
            </Inset>
          </Stack>
        </Modal>
        <Modal
          open={longModalOpen}
          onClose={() => setLongModalOpen(false)}
          icon={<Clock />}
          title="Restore a snapshot"
          description="The body scrolls; the buttons stay in view, also with the keyboard open."
          actions={
            <>
              <Button onClick={() => setLongModalOpen(false)}>Cancel</Button>
              <Button variant="primary" onClick={() => setLongModalOpen(false)}>
                Restore
              </Button>
            </>
          }
        >
          <Stack gap={4}>
            <Field label="Type the package name to confirm">
              <Input placeholder="notes" />
            </Field>
            {Array.from({ length: 12 }, (_, index) => (
              <p key={index}>
                Snapshot {index + 1}: the package's /data folder as it was, with its database and uploaded files.
                Restoring it stops the package, swaps the folder and starts it again.
              </p>
            ))}
          </Stack>
        </Modal>
      </Section>

      <Section title="Code">
        <div className="demo-two">
          <CodeBlock>
            <span className="bx-code-muted">curl -X PUT</span> $BRXSYS_URL/api/packages/notes \{'\n'}
            {'  '}
            <span className="bx-code-muted">-H</span> "Authorization: Bearer $TOKEN" \{'\n'}
            {'  '}
            <span className="bx-code-muted">--data-binary</span> @notes.zip
          </CodeBlock>
          <Stack gap={2}>
            <h3 className="bx-h3">Stop button</h3>
            <Row gap={2}>
              <Button icon={<Square />}>Stop</Button>
              <Button icon={<RefreshCw />}>Restart</Button>
            </Row>
          </Stack>
        </div>
      </Section>
    </Container>
  )
}
