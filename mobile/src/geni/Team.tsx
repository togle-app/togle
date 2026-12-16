import React from 'react';
import {Text} from 'react-native';
import {geniWorkerName} from '../../../src/shared/geni';
import {teamRoles, teamSkills, teamWorker, type TeamPage} from '../../../src/shared/geni-team';
import {Button, useTheme} from '../ui';
import {Card, Item, Tip, useGeni} from './Common';

export function Team({role}: {role?: TeamPage}) {
  const {view, state, client} = useGeni();
  const {s} = useTheme();
  if (!view.team) return <Tip>Open My team on {view.host} when Geni is online.</Tip>;
  if (role === 'profile') return <>
    <Text style={s.title}>Connect an isolated profile</Text>
    <Tip>On {view.host}, open Ask Geni and type /connect-profile. Choose Claude Code or Codex and sign in there. Your other accounts stay signed in.</Tip>
    <Button title="Check again" onPress={() => { client.refresh(true); client.replace({page: 'team'}); }} />
  </>;
  if (!role) return <>
    <Text style={s.h2}>My team</Text>
    <Text style={s.secondary}>Choose a job. I’ll show you which profile handles it on {view.host}.</Text>
    <Card>
      {teamRoles.map(key => {
        const member = view.team?.find(m => m.role === key);
        const worker = member && teamWorker(view, member);
        return <Item key={key} icon="slash" title={teamSkills[key].name + ' agent'}
          detail={worker ? geniWorkerName(worker) : member ? 'Review profile' : teamSkills[key].summary}
          onPress={() => client.push({page:'team', role: key})} />;
      })}
      <Item title="Connect an isolated profile" icon="plus" onPress={() => client.push({page:'team', role:'profile'})} />
    </Card>
  </>;
  const skill = teamSkills[role];
  const member = view.team.find(m => m.role === role);
  const worker = member && teamWorker(view, member);
  const report = member && view.runs.find(r => r.teamId === member.id);
  const job = member && view.schedules.find(j => j.call.team?.id === member.id && !j.finished);
  const run = async () => {
    if (!member || !worker) return;
    const result = await client.change({op: 'team-run', id: member.id});
    if (result?.id) client.push({page: 'report', id: result.id});
  };
  return <>
    <Text style={s.h2}>{skill.name} agent</Text>
    <Text style={s.text}>{skill.summary}</Text>
    {member && worker ? <Card>
      <Text style={s.title}>{geniWorkerName(worker)}</Text>
      <Text style={s.secondary}>{member.billing === 'api' ? 'API + MCP · billed per use' : 'Uses your subscription'}</Text>
      <Text style={s.text}>{skill.access} I’ll ask for a private review only.</Text>
      <Button primary title={'Run ' + skill.name + ' check'} disabled={state.busy || !view.connection.tools} onPress={() => { run(); }} />
      {!view.connection.tools && <Tip>Choose a chat model with actions to run this check.</Tip>}
      {report && <Item title="Latest check" detail={report.result || report.status} onPress={() => client.push({page:'report', id:report.id})} />}
      {job && <Item title={job.paused ? 'Review paused' : 'Weekday review'} onPress={() => client.show('calls')} />}
    </Card> : <>
      <Tip>{member ? 'The approved profile is unavailable. ' : ''}On {view.host}, type /{role}-agent in Ask Geni. Choose the CLI profile there and approve the connection. Then come back here.</Tip>
      <Button title="Check again" onPress={() => { client.refresh(true); }} />
    </>}
    <Button link title="My team" onPress={() => client.replace({page: 'team'})} />
  </>;
}
