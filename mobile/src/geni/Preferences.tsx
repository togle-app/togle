import { assistantName, ASSISTANT_PURPOSE, routeLabel, validAssistantName } from '../../../src/shared/geni-presence';
import { Memory } from './Memory';
import { Team } from './Team';
import React, { useState } from 'react';
import { Text, View } from 'react-native';
import { type GeniSkill } from '../../../src/shared/geni';
import { type GeniPage } from '../../../src/shared/geni-client';
import { GENI_SKILLS, safeSkillKey } from '../../../src/shared/geni-logic';
import { Button, useTheme } from '../ui';
import { Card, Chip, Field, Item, Tip, g, useGeni } from './Common';

function AssistantName({current}: {current: string}) {
  const { s } = useTheme();
  const { client, state } = useGeni();
  const [name, setName] = useState(current);
  const trimmed = name.trim();
  const valid = validAssistantName(trimmed);
  return <Card>
    <Field label="Assistant name" value={name} maxLength={24} onChangeText={setName} autoCorrect={false} />
    <Text style={s.secondary}>{valid ? ASSISTANT_PURPOSE : 'Start with a letter. Use up to 24 characters.'}</Text>
    {trimmed !== current && <Button title="Save name" disabled={!valid || state.busy} primary
      onPress={() => { client.change({ op: 'assistant-name', name: trimmed }); }} />}
  </Card>;
}

function Settings() {
  const { client, state, view } = useGeni();
  const { s } = useTheme();
  const [clear, confirm] = useState(false);
  const event = state.mode === 'meeting' ? state.event : undefined;
  const clearHistory = async () => {
    if (await client.change({ op: 'clear', event, mode: state.mode })) {
      client.setDraft('');
      confirm(false);
    }
  };
  return (
    <>
      <Text accessibilityRole="header" style={s.h2}>Geni settings</Text>
      {view.assistant && <AssistantName key={view.assistant} current={assistantName(view)} />}
      <Card>
        <Text style={s.title}>{view.host}</Text>
        <Text style={s.secondary}>{routeLabel(view.connection) || 'Set up AI'} · {view.connection.available ? view.connection.tools ? 'Connected' : 'Chat only' : 'Offline'}</Text>
        <Text style={s.meta}>AI suggestions {view.proactive ? 'on' : 'off'}. Change the AI connection, desktop permissions and suggestions on this computer.</Text>
      </Card>
      <Card>
        {!!view.spaces?.length && <Item title="Geni workspaces" detail={view.spaces.find(space => space.current)?.name}
          onPress={() => client.push({page: 'spaces'})} />}
        {view.memory && <Item title={'What ' + assistantName(view) + ' remembers'} detail={view.memory.enabled ? 'Preferences and learned habits' : 'Learning paused'}
          onPress={() => client.push({page: 'memory'})} />}
        <Item title="My skills" divider icon="slash" detail="Save and edit shortcuts" onPress={() => client.push({page: 'skills'})} />
        <Item title="Usage & reserve" icon="usage" divider detail={'Keep ' + view.reserve + '% available'} onPress={() => client.push({page: 'usage'})} />
        <Item title="Agent accounts" icon="agents" divider detail="Sign-ins across linked devices" disabled={view.paused}
          onPress={() => client.push({page: 'workers'})} />
        <Item title="Calendars" icon="calendar" divider detail="Google and Outlook" onPress={() => client.push({page: 'calendars'})} />
      </Card>
      {!!state.messages.length && (clear ? <Card>
        <Text style={s.text}>Remove this conversation from {view.host} and its connected phones?</Text>
        <Button title="Confirm clear" disabled={state.busy} danger onPress={clearHistory} />
        <Button title="Keep" link onPress={() => confirm(false)} />
      </Card> : <Button title="Clear this conversation" danger onPress={() => confirm(true)} />)}
    </>
  );
}

function Workspaces() {
  const { view, client, state } = useGeni();
  const { s } = useTheme();
  return <>
    <Text style={s.h2}>Geni workspaces</Text>
    <Text style={s.secondary}>Choose a workspace on {view.host}. You can change phone access for each one on the desktop.</Text>
    <Card>
      {view.spaces?.map((item, index) => <Item key={item.id} title={item.name} icon="agents" divider={index > 0}
        detail={[item.current && 'Selected', item.status, item.count > 0 && item.count + ' to review'].filter(Boolean).join(' · ')}
        selected={item.current} disabled={item.current || state.busy}
        onPress={() => { client.change({op: 'space-switch', id: item.id}); }} />)}
    </Card>
  </>;
}

function Skills() {
  const { client, view } = useGeni();
  const { s } = useTheme();
  return (
    <>
      <View style={g.row}>
        <Text style={[s.h2, s.grow]}>My skills</Text>
        <Chip icon="plus" label="New skill" active onPress={() => client.push({page: 'skill'})} />
      </View>
      <Text style={s.secondary}>Type / in Ask Geni to see skills for the current conversation.</Text>
      {view.team && <Card><Item title="My team" icon="slash" detail="Set up email, Jira, Slack and GitHub agents" onPress={() => client.push({page:'team'})} /></Card>}
      {!view.skills.length ? <Tip>Save a request you use often, like “Show me what’s blocking the release and who needs an answer.”</Tip> :
        <Card>
          {view.skills.map((skill, i) => <Item key={skill.id} title={skill.name} detail={'/' + skill.key} icon="slash"
            divider={i > 0} onPress={() => client.push({page: 'skill', id: skill.id})} />)}
        </Card>}
    </>
  );
}

function SkillEditor({ skill, initial, draft }: { skill?: GeniSkill; initial?: string; draft?: string }) {
  const { client, view, state } = useGeni();
  const { s } = useTheme();
  const [original] = useState(skill);
  const [name, setName] = useState((skill?.name ?? initial ?? '').slice(0, 60));
  const [key, setKey] = useState(skill?.key);
  const [instructions, setText] = useState(skill?.instructions ?? draft ?? '');
  const [remove, confirm] = useState(false);
  const slug = safeSkillKey(key ?? name);
  const conflict = GENI_SKILLS.some(row => row[0] === slug) || view.skills.some(row => row.key === slug && row.id !== original?.id);
  const save = async (deleting: boolean) => {
    const result = await client.change(deleting && original ? { op: 'delete-skill', id: original.id, version: original.version } :
      { op: 'save-skill', id: original?.id, version: original?.version, name, key: slug, instructions });
    if (result) client.back();
  };
  return (
    <>
      <Text style={s.h2}>{original ? 'Edit skill' : 'Create a skill'}</Text>
      <Field label="Name" value={name} placeholder="Morning review" maxLength={60} onChangeText={setName} />
      <Field label="Shortcut" value={key ?? slug} placeholder="morning-review" maxLength={32} autoCapitalize="none"
        autoCorrect={false} onChangeText={value => setKey(value.replace(/^\//, ''))} onBlur={() => setKey(slug)} />
      {conflict && <Tip warn>That shortcut is already in use.</Tip>}
      <Field label="Instructions" value={instructions} onChangeText={setText} multiline
        placeholder="Review recent agent activity for {input}. Share the three most important decisions." />
      <Text style={s.secondary}>Use {'{input}'} for details after /{slug || 'shortcut'}. This skill is shared with phones allowed on {view.host}.</Text>
      <Button title="Save skill" primary disabled={!name.trim() || !instructions.trim() || !slug || conflict || state.busy}
        onPress={() => { save(false); }} />
      {original && (remove ? <>
        <Button title="Confirm delete" disabled={state.busy} danger onPress={() => { save(true); }} />
        <Button title="Keep" link onPress={() => confirm(false)} />
      </> : <Button title="Delete skill" danger onPress={() => confirm(true)} />)}
    </>
  );
}

export function Preferences({page}: {page: GeniPage}) {
  const { view } = useGeni();
  switch (page.page) {
    case 'spaces': return <Workspaces />;
    case 'team': return <Team role={page.role} />;
    case 'memory': return <Memory edit={page.edit} initial={page.initial} />;
    case 'settings': return <Settings />;
    case 'skills': return <Skills />;
    case 'skill': {
      const skill = view.skills.find(row => row.id === page.id);
      return page.id && !skill ? <Tip>This skill is no longer available.</Tip> : <SkillEditor skill={skill} initial={page.name} draft={page.instructions} />;
    }
  }
  return null;
}
