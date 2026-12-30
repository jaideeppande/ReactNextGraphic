import React, { useEffect, useMemo, useReducer, useState } from 'react';
import {
  Animated,
  Image,
  Pressable,
  SafeAreaView,
  ScrollView,
  StyleSheet,
  Text,
  View,
  useAnimatedValue,
} from 'react-native';
import { TaskRow } from './TaskRow';
import { initialTasks, reducer } from './state';
import { colors } from './theme';
import { Filter } from './types';

const filters: Filter[] = ['All', 'Active', 'Done'];

function Progress({ value }: { value: number }) {
  const width = useAnimatedValue(value);
  useEffect(() => {
    Animated.timing(width, { toValue: value, duration: 350, useNativeDriver: false }).start();
  }, [value]);
  return (
    <View style={styles.track}>
      <Animated.View style={[styles.fill, { flexGrow: width }]} />
      <Animated.View style={{ flexGrow: width.interpolate({ inputRange: [0, 1], outputRange: [1, 0] }) }} />
    </View>
  );
}

function Tab({ label, active, onPress }: { label: string; active: boolean; onPress: () => void }) {
  return (
    <Pressable onPress={onPress} style={[styles.tab, active && styles.tabActive]}>
      <Text style={[styles.tabText, active && styles.tabTextActive]}>{label}</Text>
    </Pressable>
  );
}

export default function App() {
  const [tasks, dispatch] = useReducer(reducer, initialTasks);
  const [filter, setFilter] = useState<Filter>('All');

  const done = tasks.filter(t => t.done).length;
  const visible = useMemo(
    () => tasks.filter(t => filter === 'All' || t.done === (filter === 'Done')),
    [tasks, filter],
  );

  return (
    <SafeAreaView style={styles.screen}>
      <View style={styles.header}>
        <Image source={require('./assets/logo.png')} style={styles.logo} />
        <View style={styles.heading}>
          <Text style={styles.title}>Tasks</Text>
          <Text style={styles.subtitle}>
            {done} of {tasks.length} done
          </Text>
        </View>
        {done > 0 && (
          <Pressable onPress={() => dispatch({ type: 'clear' })} style={styles.clear}>
            <Text style={styles.clearText}>Clear done</Text>
          </Pressable>
        )}
      </View>

      <Progress value={tasks.length === 0 ? 0 : done / tasks.length} />

      <View style={styles.tabs}>
        {filters.map(f => (
          <Tab key={f} label={f} active={f === filter} onPress={() => setFilter(f)} />
        ))}
      </View>

      <ScrollView testID="list" style={styles.list} contentContainerStyle={styles.listContent}>
        {visible.map(t => (
          <TaskRow
            key={t.id}
            task={t}
            onToggle={id => dispatch({ type: 'toggle', id })}
            onRemove={id => dispatch({ type: 'remove', id })}
          />
        ))}
        {visible.length === 0 && <Text style={styles.empty}>Nothing here</Text>}
      </ScrollView>

      <Pressable
        testID="add"
        onPress={() => dispatch({ type: 'add', title: `New task ${tasks.length + 1}`, priority: 'medium' })}
        style={({ pressed }) => [styles.add, { opacity: pressed ? 0.8 : 1 }]}>
        <Text style={styles.addText}>Add task</Text>
      </Pressable>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.background, paddingHorizontal: 20 },
  header: { flexDirection: 'row', alignItems: 'center', gap: 14, paddingTop: 20 },
  logo: { width: 48, height: 48, borderRadius: 14 },
  heading: { flex: 1 },
  title: { color: colors.text, fontSize: 28, fontWeight: '700', letterSpacing: -0.5 },
  subtitle: { color: colors.muted, fontSize: 14 },
  clear: { paddingVertical: 8, paddingHorizontal: 12, borderRadius: 10, backgroundColor: colors.card },
  clearText: { color: colors.accent, fontSize: 13, fontWeight: '600' },
  track: {
    flexDirection: 'row',
    height: 6,
    marginTop: 18,
    borderRadius: 3,
    overflow: 'hidden',
    backgroundColor: colors.card,
  },
  fill: { backgroundColor: colors.accent, borderRadius: 3 },
  tabs: { flexDirection: 'row', gap: 8, marginTop: 18, marginBottom: 14 },
  tab: { paddingVertical: 8, paddingHorizontal: 16, borderRadius: 20, backgroundColor: colors.card },
  tabActive: { backgroundColor: colors.accent },
  tabText: { color: colors.muted, fontSize: 14, fontWeight: '600' },
  tabTextActive: { color: '#ffffff' },
  list: { flex: 1, borderRadius: 16 },
  listContent: { gap: 10, paddingBottom: 16 },
  empty: { color: colors.muted, textAlign: 'center', paddingVertical: 40 },
  add: {
    marginTop: 12,
    marginBottom: 16,
    paddingVertical: 16,
    borderRadius: 16,
    alignItems: 'center',
    backgroundColor: colors.accent,
    shadowColor: colors.accent,
    shadowOpacity: 0.45,
    shadowRadius: 12,
    shadowOffset: { width: 0, height: 6 },
  },
  addText: { color: '#ffffff', fontSize: 16, fontWeight: '700' },
});
