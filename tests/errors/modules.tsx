import React from 'react';
import { Text } from 'react-native';
import _ from 'lodash'; // @error 3: lodash
import { gone } from './missing'; // @error 4: missing

class Old extends React.Component {} // @error 6: class
async function load() {} // @error 7: async
console.log('hello'); // @error 8: module level

export default function App() {
  return <Text>x</Text>;
}
