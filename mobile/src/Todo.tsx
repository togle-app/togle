import React, { useEffect, useImperativeHandle, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Keyboard,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from 'react-native';
import { deviceStore } from './account';
import { TaskViews, SharedTasks } from './TaskViews';
import type { Device, Request, Task } from './device-client';
import { AgentMark, agentName, Icon } from './icons';
import { Button, ErrorMessage, Sheet, usePageTitle, useTheme } from './ui';

export type WaitingQuestion = { host: Device; task: Task; request: Request };
type Item = { id: string; title: string; done: boolean };
const storageKey = 'personal-todos-v1';

function isItem(value: unknown): value is Item {
  if (!value || typeof value !== 'object') return false;
  const item = value as Partial<Item>;
  return typeof item.id === 'string' && typeof item.title === 'string' && typeof item.done === 'boolean';
}

export type TodoActions = { add(title: string): boolean };

export function Todo({
  schedules,
  actions,
  userId,
  waiting,
  onOpen,
}: {
  userId: string;
  actions?: React.Ref<TodoActions>;
  schedules?: React.ReactNode;
  waiting: WaitingQuestion[];
  onOpen(host: Device, task: Task): void;
}) {
  const { s, colors } = useTheme();
  const heading = usePageTitle();
  const { width, fontScale } = useWindowDimensions();
  const narrow = width / fontScale < 360;
  const store = useMemo(() => deviceStore(userId), [userId]);
  const [items, setItems] = useState<Item[]>();
  const [draft, setDraft] = useState('');
  const draftText = useRef('');
  const [menu, setMenu] = useState<Item>();
  const [edit, setEdit] = useState<string>();
  const [error, setError] = useState('');
  const [failedWrite, setFailedWrite] = useState(false);
  const [reload, setReload] = useState(0);
  // Update the visible list synchronously across taps, and serialize the writes behind it.
  const latest = useRef<Item[] | undefined>(undefined);
  const wanted = useRef<Item[] | undefined>(undefined);
  const writing = useRef(false);

  useEffect(() => {
    let active = true;
    store.read<unknown>(storageKey).then(
      value => {
        if (!active) return;
        if (value !== null && !(Array.isArray(value) && value.every(isItem) && new Set(value.map(item => item.id)).size === value.length)) {
          setError('Could not read your tasks on this phone.');
          return;
        }
        latest.current = value ?? [];
        setItems(latest.current);
      },
      () => {
        if (active) setError('Could not read your tasks on this phone.');
      },
    );
    return () => {
      active = false;
      latest.current = undefined;
    };
  }, [store, reload]);

  /**
   * A change is on the screen at the press and written to the phone behind it. Writes go one after the other and the
   * newest list wins. A failed save leaves the edits visible so the next edit or retry can save them all.
   */
  function change(update: (list: Item[]) => Item[]) {
    if (!latest.current) return;
    const next = update(latest.current);
    latest.current = next;
    setItems(next);
    setError('');
    setFailedWrite(false);
    wanted.current = next;
    if (!writing.current) write();
  }

  async function write() {
    writing.current = true;
    try {
      while (wanted.current) {
        const next = wanted.current;
        wanted.current = undefined;
        try {
          await store.write(storageKey, next);
        } catch {
          // A newer snapshot includes this edit. Give it its own write before asking for a retry.
          if (wanted.current) continue;
          setFailedWrite(true);
          setError('Could not save your tasks. Try again.');
        }
      }
    } finally {
      writing.current = false;
    }
  }

  function addTitle(value: string) {
    const title = value.trim();
    if (!latest.current || !title) return false;
    const id =
      Date.now().toString(36) + '-' + Math.random().toString(36).slice(2);
    change(list => [{ id, title, done: false }, ...list]);
    return true;
  }

  // A reviewed Geni finding uses this same list and serialized phone writer.
  useImperativeHandle(actions, () => ({ add: addTitle }));

  function add() {
    if (!addTitle(draftText.current)) return;
    draftText.current = '';
    setDraft('');
    Keyboard.dismiss();
  }

  function closeMenu() {
    setMenu(undefined);
    setEdit(undefined);
  }

  function editItem() {
    const title = edit?.trim();
    if (!items || !menu || !title) return;
    change(list => list.map(item => (item.id === menu.id ? { ...item, title } : item)));
    closeMenu();
  }

  const ordered = [...(items ?? [])].sort(
    (a, b) => Number(a.done) - Number(b.done),
  );
  return (
    <>
      <View style={styles.heading}>
        <Text accessibilityRole="header" style={heading}>
          Tasks
        </Text>
        <Text style={s.subtitle}>
          {new Intl.DateTimeFormat(undefined, {
            weekday: 'long',
            month: 'long',
            day: 'numeric',
          }).format(new Date())}
        </Text>
      </View>
      <TaskViews schedules={schedules}>
      <View style={styles.add}>
        <TextInput
          accessibilityLabel="Add a task"
          testID="todo-draft"
          maxLength={240}
          style={[s.field, styles.addField, s.grow]}
          placeholder="Add a task"
          placeholderTextColor={colors.muted}
          value={draft}
          onChangeText={value => {
            draftText.current = value;
            setDraft(value);
          }}
          returnKeyType="done"
          onSubmitEditing={add}
        />
        <Button
          title="Add"
          primary
          disabled={!items || !draft.trim()}
          onPress={add}
        />
      </View>
      {!!waiting.length && (
        <View style={styles.section}>
          <Text accessibilityRole="header" style={s.section}>
            Waiting for you
          </Text>
          <View style={s.panel}>
            {waiting.map(({ host, task, request }, index) => (
              <View
                key={JSON.stringify([host.device, task.key, request.id])}
                style={[styles.waiting, index > 0 && s.divider]}
              >
                <View style={styles.mark}>
                  <AgentMark agent={task.agent} />
                </View>
                <View
                  style={[
                    s.grow,
                    styles.questionBody,
                    !narrow && styles.questionInline,
                  ]}
                >
                  <View style={!narrow && s.grow}>
                    <Text style={s.title}>{task.title}</Text>
                    <Text style={[s.meta, styles.from]}>
                      {agentName(task.agent)} · {host.name}
                    </Text>
                    <Text
                      style={[s.secondary, styles.asked, { color: colors.ink }]}
                      numberOfLines={3}
                    >
                      {request.question}
                    </Text>
                  </View>
                  <Button
                    title="Reply"
                    accessibilityLabel={'Reply to ' + task.title}
                    style={narrow && styles.inlineAction}
                    onPress={() => onOpen(host, task)}
                  />
                </View>
              </View>
            ))}
          </View>
        </View>
      )}
      <SharedTasks/>
      <View style={styles.section}>
        <View style={styles.listHeader}>
          <View style={s.grow}>
            <Text accessibilityRole="header" style={s.section}>
              My tasks
            </Text>
            <Text style={s.meta}>On this phone</Text>
          </View>
          {!!items?.length && (
            <Button
              title="Clear list"
              link
              onPress={() => {
                Alert.alert(
                  'Clear local tasks?',
                  'This removes all local tasks saved on this phone.',
                  [
                    { text: 'Cancel', style: 'cancel' },
                    {
                      text: 'Clear list',
                      style: 'destructive',
                      onPress: () => change(() => []),
                    },
                  ],
                );
              }}
            />
          )}
        </View>
        <ErrorMessage message={error} />
        {!!failedWrite && (
          <Button
            title="Retry save"
            onPress={() => change(list => list)}
            style={styles.inlineAction}
          />
        )}
        {!items && !error && (
          <ActivityIndicator
            color={colors.accent}
            accessibilityLabel="Loading local tasks"
          />
        )}
        {!items && !!error && (
          <Button
            title="Try again"
            onPress={() => {
              setError('');
              setReload(value => value + 1);
            }}
          />
        )}
        {items && (
          <View style={s.panel}>
            {ordered.length ? (
              ordered.map((item, index) => (
                <View
                  key={item.id}
                  style={[styles.todoRow, index > 0 && s.divider]}
                >
                  <Pressable
                    accessibilityRole="checkbox"
                    accessibilityLabel={item.title}
                    accessibilityState={{ checked: item.done }}
                    android_ripple={{ color: colors.line }}
                    style={[styles.toggle, s.grow]}
                    onPress={() =>
                      change(list =>
                        list.map(current =>
                          current.id === item.id
                            ? { ...current, done: !current.done }
                            : current,
                        ),
                      )
                    }
                  >
                    <View
                      style={[
                        styles.checkbox,
                        {
                          borderColor: item.done ? colors.accent : colors.line,
                        },
                        item.done && { backgroundColor: colors.tint },
                      ]}
                    >
                      {item.done && (
                        <Icon name="check" color={colors.accent} size={14} />
                      )}
                    </View>
                    <Text
                      style={[
                        s.text,
                        s.grow,
                        item.done && [
                          styles.completed,
                          { color: colors.muted },
                        ],
                      ]}
                    >
                      {item.title}
                    </Text>
                  </Pressable>
                  <Pressable
                    accessibilityRole="button"
                    accessibilityLabel={'Options for ' + item.title}
                    android_ripple={{
                      color: colors.line,
                      borderless: true,
                      radius: 22,
                    }}
                    style={styles.more}
                    onPress={() => {
                      setMenu(item);
                    }}
                  >
                    <Icon name="more" color={colors.ink} size={19} />
                  </Pressable>
                </View>
              ))
            ) : (
              <Text style={[s.secondary, styles.empty]}>
                Nothing on your list. Add what you need to do today.
              </Text>
            )}
          </View>
        )}
      </View>
      <Sheet open={!!menu} onClose={closeMenu}>
        {menu && (
          <>
            <Text accessibilityRole="header" style={s.h2}>
              {edit === undefined ? menu.title : 'Edit task'}
            </Text>
            {edit === undefined ? (
              <>
                <Button
                  title="Edit task"
                  onPress={() => setEdit(menu.title)}
                />
                <Button
                  title="Remove task"
                  danger
                  onPress={() => {
                    if (!items) return;
                    Alert.alert('Remove this task?', menu.title, [
                      { text: 'Cancel', style: 'cancel' },
                      {
                        text: 'Remove',
                        style: 'destructive',
                        onPress: () => {
                          change(list => list.filter(item => item.id !== menu.id));
                          closeMenu();
                        },
                      },
                    ]);
                  }}
                />
              </>
            ) : (
              <>
                <TextInput
                  accessibilityLabel="Task title"
                  testID="todo-edit"
                  maxLength={240}
                  autoFocus
                  style={s.field}
                  value={edit}
                  onChangeText={setEdit}
                  returnKeyType="done"
                  onSubmitEditing={editItem}
                />
                <Button
                  title="Save"
                  primary
                  onPress={editItem}
                  disabled={!edit.trim()}
                />
              </>
            )}
            <Button title="Cancel" link onPress={closeMenu} />
          </>
        )}
      </Sheet>
      </TaskViews>
    </>
  );
}

const styles = StyleSheet.create({
  heading: { gap: 7, marginBottom: 4 },
  add: { flexDirection: 'row', alignItems: 'stretch', gap: 8 },
  addField: { borderRadius: 8, paddingHorizontal: 11 },
  section: { gap: 10, marginTop: 11 },
  waiting: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    paddingHorizontal: 12,
    paddingVertical: 10,
  },
  mark: { alignSelf: 'flex-start', marginTop: 4 },
  questionBody: { gap: 8 },
  questionInline: { flexDirection: 'row', alignItems: 'center' },
  inlineAction: { alignSelf: 'flex-start' },
  from: { marginTop: 3 },
  asked: { marginTop: 5 },
  empty: { padding: 18 },
  listHeader: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 12,
  },
  todoRow: { flexDirection: 'row', alignItems: 'center', paddingRight: 8 },
  toggle: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 12,
    minHeight: 59,
    paddingHorizontal: 15,
    paddingVertical: 14,
  },
  checkbox: {
    width: 19,
    height: 19,
    borderRadius: 5,
    borderWidth: 1.5,
    alignItems: 'center',
    justifyContent: 'center',
  },
  more: {
    width: 48,
    height: 48,
    alignItems: 'center',
    justifyContent: 'center',
  },
  completed: { textDecorationLine: 'line-through' },
});
